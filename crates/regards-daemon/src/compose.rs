//! Writing and sending mail (Phase 2): drafts, replies and forwards, and the
//! outbox's user-facing side. Sending itself is the outbox runner's job
//! ([`crate::sender`]). Only the `ui` principal reaches these for now; agents
//! get them through access levels and holds (ADR-0012).

use crate::State;
use regards_core::agents::Access;
use regards_core::compose::{self, CopyKind, Outgoing};
use regards_core::executor::Executor;
use regards_core::headers::{self, Person, WrittenTo};
use regards_core::invisible;
use regards_ipc::protocol::{
    DraftAttachFileParams, DraftAttachImageParams, DraftAttachment, DraftCheckResult, DraftCreateParams,
    DraftDetachParams, DraftForwardParams, DraftHtmlParams, DraftImage, DraftImagesResult, DraftKept, DraftListParams,
    DraftListResult, DraftOffer, DraftRef, DraftReplyParams, DraftReviseParams, DraftSendParams, DraftSendResult,
    DraftSetFromParams, DraftUpdateParams, DraftView, FileOrigin, MessageHtml, MessageRef, OutboxEntryView,
    OutboxListResult, OutboxRef, OutboxRescheduleParams, OutboxState, OutboxUndoResult, RpcError, codes,
};
use regards_store::drafts::{self, Content, Draft, Edit};
use regards_store::identities::{self, Identity};
use regards_store::marks::{self, Mark};
use regards_store::notices::{self, Kind, NewNotice};
use regards_store::outbox::{self, Entry, NewEntry, State as EntryState};
use regards_store::routes;
use regards_store::{StoreError, accounts, agent_sends, mailboxes, messages, signatures};
use rusqlite::Transaction;
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};

/// ADR-0010 §4: undo send for 10 s by default; a minute at most.
const DEFAULT_UNDO_SECONDS: u32 = 10;
const MAX_UNDO_SECONDS: u32 = 60;
/// More recipients than this is a mailing, not a message.
const MAX_RECIPIENTS: usize = 100;
/// Bodies larger than this are not a typed message.
const MAX_BODY: usize = 2 * 1024 * 1024;
/// Most mail servers take messages up to about 25 MB (attachments grow by a third in transit).
pub(crate) const MAX_ATTACHMENTS: u64 = 25 * 1024 * 1024;
/// An image in the text: at most this big …
const MAX_IMAGE: u64 = 5 * 1024 * 1024;
/// … and all of a draft's together, so they reach the editor in one piece.
const MAX_IMAGES: u64 = 10 * 1024 * 1024;
/// An image just added is kept this long even if a save does not have it yet.
const IMAGE_GRACE_MS: i64 = 60_000;
/// Images a message's text may carry.
const IMAGE_TYPES: &[&str] = &["image/png", "image/jpeg", "image/gif", "image/webp"];

pub(crate) async fn create(state: &State, params: DraftCreateParams, by_person: bool) -> Result<Value, RpcError> {
    check_content(&params.to, &params.cc, &params.bcc, &params.body)?;
    let words = markdown_words(params.markdown.as_deref(), &params.body)?;
    // What an agent writes loses the characters that hide words (ADR-0023 §4).
    let mut params = params;
    if !by_person {
        params.subject = invisible::strip(&params.subject);
        params.body = invisible::strip(&params.body);
        check_blank_lines(&params.body)?;
        for people in [&mut params.to, &mut params.cc, &mut params.bcc] {
            clean_people(people);
        }
    }
    let account_id = params.account_id.clone();
    // Who it goes from, and the signature that adds: a formatted one goes in
    // whole, its pictures kept before the draft is made.
    let (identity, signature, signature_name) = {
        let (account_id, identity_id) = (account_id.clone(), params.identity_id);
        state
            .store
            .read(move |conn| {
                let account =
                    accounts::get(conn, &account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
                let identity = identity_of(conn, &account, identity_id)?;
                let signature = formatted_of(conn, &identity)?;
                let name = signature_name_of(conn, &identity)?;
                Ok((identity, signature, name))
            })
            .await
            .map_err(conflict)?
    };
    let formatted = keep_formatted(state, signature).await?;
    let parts = Parts::record(
        &identity.signature,
        formatted.as_ref(),
        Below::Nothing,
        Parts {
            signature: signature_name,
            ..Parts::default()
        },
    );
    let (body, html) = match &words {
        Some(words) => (
            format!("{}{}", words.text, compose::signature_block(&identity.signature)),
            Some(words.with(&identity.signature, formatted.as_ref(), Below::Nothing)),
        ),
        None => {
            let body = format!("{}{}", params.body, compose::signature_block(&identity.signature));
            let html = new_html(&body, "", formatted.as_ref(), None);
            (body, html)
        }
    };
    let now = now_ms();
    let id = state
        .store
        .write(move |tx| {
            accounts::get(tx, &account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let content = Content {
                to: params.to,
                cc: params.cc,
                bcc: params.bcc,
                subject: params.subject,
                body,
                identity_id: stored(&identity),
                html: html.as_ref().map(|(html, _)| html.clone()),
                parts,
                ..Content::default()
            };
            let id = drafts::create(tx, &account_id, &content, now)?;
            if let (Some(formatted), Some((_, ids))) = (&formatted, &html) {
                formatted.attach(tx, id, ids)?;
            }
            Ok(id)
        })
        .await
        .map_err(conflict)?
        .value;
    view(state, id, by_person).await
}

/// Who a reply or forward goes out from, and what the composer is offered.
struct FromSelection {
    /// The account the draft goes under: the mailbox's, unless a pair the
    /// person declared switched it.
    account_id: String,
    identity: Identity,
    /// Another account's identity, to offer the composer ("written to
    /// me@qq.com — reply from that account?"). Never taken on its own.
    offer: Option<Identity>,
}

/// Who a reply or forward of a message in `account`'s mail goes out from.
///
/// Mail the person wrote from one of their own addresses — this account's,
/// or a pair they declared ([`routes`]) — to somebody else is a follow-up
/// to what they sent. It often arrives here as an Always copy; `From` says
/// who wrote it, so that identity is picked first, whatever the delivery
/// header says about where the copy landed. A note written only to the
/// person's own addresses is still mail they received and keeps the order
/// below.
///
/// Otherwise the address it was written to picks: one of the account's own
/// identities, or, across accounts, a declared pair, the only thing that
/// switches the draft by itself. First what the sender wrote (`To`, then
/// `Cc`): the first of the person's addresses there, so mail written to two
/// of them is answered from the one the sender put first. Only then the
/// delivery headers, where a declared pair comes before the account's own
/// address: the mailbox's address is on all it receives, so mail forwarded
/// into it is answered from the address it was forwarded from.
///
/// Only the person's app takes a declared pair or follows `From` back
/// (`by_person`): whoever sent the mail wrote those headers, so an address
/// of an account they did not declare is offered to the composer instead,
/// and the draft stays in the account that holds the mail. Agents never go
/// across and never follow `From`, and are not offered anything (ADR-0012).
///
/// The mailbox's own address in the delivery headers picks its identity
/// but says nothing about who the mail was for: Gmail, for one, puts it on
/// everything it receives. So the composer is still offered another
/// account's identity written to, as when nothing matched at all.
fn from_selection(
    conn: &rusqlite::Connection,
    account: &accounts::Account,
    written_to: &WrittenTo,
    written_by: Option<&str>,
    by_person: bool,
) -> Result<FromSelection, StoreError> {
    let here = |identity: Identity| FromSelection {
        account_id: account.id.clone(),
        identity,
        offer: None,
    };
    let routed = |route: routes::Route| FromSelection {
        account_id: route.identity.account_id.clone(),
        identity: route.identity,
        offer: None,
    };
    // Another account's identity at one of the mail's addresses: offered to
    // the person, never taken on its own.
    let offered = |identity: Identity| -> Result<FromSelection, StoreError> {
        let mut offer = None;
        if by_person {
            for address in written_to.all().chain(written_by) {
                if let Some(found) = identities::for_address_any_account(conn, &[address])?
                    && found.account_id != account.id
                {
                    offer = Some(found);
                    break;
                }
            }
        }
        Ok(FromSelection {
            offer,
            ..here(identity)
        })
    };
    // Mail the person wrote themselves to somebody else, copied back into
    // their mailbox by an Always copy: `From` is the address they wrote from
    // (this account's, or a pair they declared) and at least one recipient
    // is not theirs. Follow it up from `From`, before the delivery headers,
    // which only say where the copy arrived. A note to themselves is not
    // this: all its recipients are theirs, so it stays ordinary received
    // mail. Only the person's app does this; agents never follow `From`.
    if by_person && let Some(from) = written_by {
        let mine = |address: &str| -> Result<bool, StoreError> {
            Ok(identities::for_addresses(conn, &account.id, &[address])?.is_some()
                || routes::for_addresses(conn, &account.id, &[address])?.is_some())
        };
        let someone_else = written_to
            .sender
            .iter()
            .map(|address| mine(address))
            .collect::<Result<Vec<_>, _>>()?
            .iter()
            .any(|is_mine| !is_mine);
        if mine(from)? && someone_else {
            if let Some(found) = identities::for_addresses(conn, &account.id, &[from])? {
                return Ok(here(found));
            }
            if let Some(found) = routes::for_addresses(conn, &account.id, &[from])? {
                return Ok(routed(found));
            }
        }
    }
    // What the sender wrote: the first of the person's addresses.
    for address in &written_to.sender {
        if let Some(found) = identities::for_addresses(conn, &account.id, &[address.as_str()])? {
            return Ok(here(found));
        }
        if by_person && let Some(found) = routes::for_addresses(conn, &account.id, &[address.as_str()])? {
            return Ok(routed(found));
        }
    }
    // Where the servers say it went: a declared pair before the mailbox's
    // own address, which is on everything it receives.
    let delivered: Vec<&str> = written_to.delivered.iter().map(String::as_str).collect();
    if by_person && let Some(found) = routes::for_addresses(conn, &account.id, &delivered)? {
        return Ok(routed(found));
    }
    if let Some(found) = identities::for_addresses(conn, &account.id, &delivered)? {
        return offered(found);
    }
    // Mail the person wrote themselves.
    if let Some(address) = written_by
        && let Some(found) = identities::for_addresses(conn, &account.id, &[address])?
    {
        return Ok(here(found));
    }
    offered(identity_of(conn, account, None)?)
}

/// The addresses a reply to mail in `account` never goes to: the account's
/// own; the one the reply goes out from, when it is another account's; and
/// the one offered, the person's too, whether they take it or not.
fn not_answered(
    conn: &rusqlite::Connection,
    account: &accounts::Account,
    found: &FromSelection,
) -> Result<Vec<String>, StoreError> {
    let mut mine: Vec<String> = identities::list(conn, &account.id)?
        .into_iter()
        .map(|who| who.email)
        .collect();
    mine.push(account.email.clone());
    if found.account_id != account.id {
        mine.push(found.identity.email.clone());
    }
    if let Some(offer) = &found.offer {
        mine.push(offer.email.clone());
    }
    Ok(mine)
}

/// A reply, addressed (Reply-To, sender, everyone for reply all) and quoted.
/// `by_person`: the person's app asked (an agent never goes across
/// accounts, ADR-0012).
pub(crate) async fn reply(state: &State, params: DraftReplyParams, by_person: bool) -> Result<Value, RpcError> {
    reply_with(state, params, "", by_person).await
}

/// [`reply`] with `written` already in it, above the signature and the quote:
/// plain text, or the params' Markdown.
pub(crate) async fn reply_with(
    state: &State,
    params: DraftReplyParams,
    written: &str,
    by_person: bool,
) -> Result<Value, RpcError> {
    // What an agent writes (the assistant's reply too) loses the characters
    // that hide words, and holds no long run of empty lines (ADR-0023 §4).
    let written = if by_person {
        written.to_owned()
    } else {
        invisible::strip(written)
    };
    if !by_person {
        check_blank_lines(&written)?;
    }
    let written = written.as_str();
    let words = markdown_words(params.markdown.as_deref(), written)?;
    let (message, source) = crate::mail::load(state, params.message_id).await?;
    let mailbox_id = message.mailbox_id;
    let mut original = headers::parse(&source);
    if !by_person {
        clean_headers(&mut original);
    }
    let written_to = original.written_to();
    let written_by = original.from.as_ref().and_then(|who| who.address.clone());
    let (account_id, identity, mine, offer, signature, signature_name) = state
        .store
        .read(move |conn| {
            let Some(mailbox) = mailboxes::get(conn, mailbox_id)? else {
                return Ok(None);
            };
            let Some(account) = accounts::get(conn, &mailbox.account_id)? else {
                return Ok(None);
            };
            let found = from_selection(conn, &account, &written_to, written_by.as_deref(), by_person)?;
            let mine = not_answered(conn, &account, &found)?;
            let signature = formatted_of(conn, &found.identity)?;
            let name = signature_name_of(conn, &found.identity)?;
            Ok(Some((
                found.account_id,
                found.identity,
                mine,
                found.offer,
                signature,
                name,
            )))
        })
        .await
        .map_err(crate::session::internal)?
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "the message's account no longer exists"))?;
    let formatted = keep_formatted(state, signature).await?;
    let text = regards_core::body::parse(&source).text;
    // None of the person's own addresses is answered.
    let me: Vec<&str> = mine.iter().map(String::as_str).collect();
    let (to, cc) = compose::reply_recipients(
        original.from.as_ref(),
        &original.reply_to,
        &original.to,
        &original.cc,
        &me,
        params.all,
    );
    let offset = params
        .utc_offset_minutes
        .filter(|offset| (-14 * 60..=14 * 60).contains(offset));
    let written = words.as_ref().map_or(written, |words| words.text.as_str());
    let above = format!("{written}{}", compose::signature_block(&identity.signature));
    let quoted_text = compose::quote_at(&text, original.from.as_ref(), original.date, offset);
    let body = format!("{above}{quoted_text}");
    // Who wrote it, before the quote takes the headers.
    let quoting = original.from.clone();
    // Formatted mail is quoted formatted; the plain text goes with it. The
    // quote is not Send, so it stays in here, clear of the await below.
    let quoted = regards_core::html::quotable(&source);
    let (html, parts) = {
        let quote = quoted.as_deref().map(|quoted| {
            move |above: &str| compose::quote_html(above, quoted, original.from.as_ref(), original.date, offset)
        });
        let quote = quote.as_ref().map(|quote| quote as &dyn Fn(&str) -> String);
        let below = || quote.map_or(Below::Text(&quoted_text), Below::Formatted);
        let html = match &words {
            Some(words) => Some(words.with(&identity.signature, formatted.as_ref(), below())),
            None => new_html(&body, &above, formatted.as_ref(), quote),
        };
        let parts = Parts::record(
            &identity.signature,
            formatted.as_ref(),
            below(),
            Parts {
                signature: signature_name,
                quoting,
                header: first_line(&quoted_text),
                ..Parts::default()
            },
        );
        (html, parts)
    };
    let content = Content {
        to,
        cc,
        bcc: Vec::new(),
        subject: compose::reply_subject(&original.subject),
        body,
        in_reply_to: original.message_id.clone(),
        references: compose::reply_references(&original.references, original.message_id.as_deref()),
        replying_to: Some(message.id),
        identity_id: stored(&identity),
        html: html.as_ref().map(|(html, _)| html.clone()),
        offer_identity_id: offer.as_ref().map(|who| who.id),
        parts,
    };
    let signature = formatted.zip(html.map(|(_, ids)| ids));
    store_new(state, account_id, content, signature, by_person).await
}

/// An email asking a mailing list to drop the person: to the address its
/// `List-Unsubscribe` link names, with what the link asks it to say, from
/// the address the list writes to (as a reply would go). No signature.
pub(crate) async fn unsubscribe_draft(
    state: &State,
    message_id: i64,
    source: &[u8],
    mailto: regards_core::unsubscribe::Mailto,
) -> Result<i64, RpcError> {
    let original = headers::parse(source);
    let written_to: Vec<String> = original
        .to
        .iter()
        .chain(&original.cc)
        .filter_map(|person| person.address.clone())
        .collect();
    let now = now_ms();
    state
        .store
        .write(move |tx| {
            let message =
                messages::get(tx, message_id)?.ok_or_else(|| StoreError::Conflict("no such message".into()))?;
            let mailbox = mailboxes::get(tx, message.mailbox_id)?
                .ok_or_else(|| StoreError::Conflict("the folder no longer exists".into()))?;
            let account = accounts::get(tx, &mailbox.account_id)?
                .ok_or_else(|| StoreError::Conflict("the message's account no longer exists".into()))?;
            let addresses: Vec<&str> = written_to.iter().map(String::as_str).collect();
            let identity = match identities::for_addresses(tx, &account.id, &addresses)? {
                Some(found) => found,
                None => identity_of(tx, &account, None)?,
            };
            let content = Content {
                to: vec![Person {
                    name: None,
                    address: Some(mailto.to),
                }],
                subject: mailto.subject,
                body: mailto.body,
                identity_id: stored(&identity),
                ..Content::default()
            };
            drafts::create(tx, &account.id, &content, now)
        })
        .await
        .map_err(conflict)
        .map(|committed| committed.value)
}

/// A forward: the original's text and headers below, nobody addressed yet.
/// `by_person`: the person's app asked (an agent never goes across
/// accounts, ADR-0012).
pub(crate) async fn forward(state: &State, params: DraftForwardParams, by_person: bool) -> Result<Value, RpcError> {
    let words = markdown_words(params.markdown.as_deref(), "")?;
    let offset = params
        .utc_offset_minutes
        .filter(|offset| (-14 * 60..=14 * 60).contains(offset));
    let (message, source) = crate::mail::load(state, params.id).await?;
    let mailbox_id = message.mailbox_id;
    let account_id = state
        .store
        .read(move |conn| Ok(mailboxes::get(conn, mailbox_id)?.map(|m| m.account_id)))
        .await
        .map_err(crate::session::internal)?
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "the message's account no longer exists"))?;
    let mut original = headers::parse(&source);
    if !by_person {
        clean_headers(&mut original);
    }
    let written_to = original.written_to();
    let written_by = original.from.as_ref().and_then(|who| who.address.clone());
    let formatted_original = regards_core::html::quotable(&source);
    // The original's files go too.
    let (text, files) = text_and_files(state, source).await?;
    // An agent's forward: each one flagged as its (ADR-0023 §9).
    let origin = (!by_person).then(|| copied_from(params.id));
    let forwarded = compose::forwarded_at(
        &text,
        original.from.as_ref(),
        &original.to,
        &original.subject,
        original.date,
        offset,
    );
    let subject = compose::forward_subject(&original.subject);
    // Who it goes from, and the signature that adds: a formatted one goes in
    // whole, its pictures kept before the draft is made.
    let (found, signature, signature_name) = state
        .store
        .read(move |conn| {
            let account =
                accounts::get(conn, &account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let found = from_selection(conn, &account, &written_to, written_by.as_deref(), by_person)?;
            let signature = formatted_of(conn, &found.identity)?;
            let name = signature_name_of(conn, &found.identity)?;
            Ok((found, signature, name))
        })
        .await
        .map_err(conflict)?;
    let formatted = keep_formatted(state, signature).await?;
    let written = words.as_ref().map_or("", |words| words.text.as_str());
    let above = format!("{written}{}", compose::signature_block(&found.identity.signature));
    let body = format!("{above}{forwarded}");
    // Who wrote it, before the forward takes the headers.
    let forwarding = original.from.clone();
    // Formatted mail is forwarded formatted; the plain text goes with it. The
    // quote is not Send, so it stays in here, clear of the await below.
    let (html, parts) = {
        let quote = formatted_original.as_deref().map(|original_html| {
            move |above: &str| {
                compose::forwarded_html(
                    above,
                    original_html,
                    original.from.as_ref(),
                    &original.to,
                    &original.subject,
                    original.date,
                    offset,
                )
            }
        });
        let quote = quote.as_ref().map(|quote| quote as &dyn Fn(&str) -> String);
        let below = || quote.map_or(Below::Text(&forwarded), Below::Formatted);
        let html = match &words {
            Some(words) => Some(words.with(&found.identity.signature, formatted.as_ref(), below())),
            None => new_html(&body, &above, formatted.as_ref(), quote),
        };
        let parts = Parts::record(
            &found.identity.signature,
            formatted.as_ref(),
            below(),
            Parts {
                signature: signature_name,
                forwarding,
                header: first_line(&forwarded),
                ..Parts::default()
            },
        );
        (html, parts)
    };
    // In the original's conversation, until its subject is changed: its
    // Message-ID alone is enough to find it, and tells the new recipients
    // nothing of the rest of the conversation.
    let references: Vec<String> = original.message_id.iter().cloned().collect();
    let now = now_ms();
    let id = state
        .store
        .write(move |tx| {
            accounts::get(tx, &found.account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let content = Content {
                subject,
                body,
                identity_id: stored(&found.identity),
                html: html.as_ref().map(|(html, _)| html.clone()),
                offer_identity_id: found.offer.as_ref().map(|who| who.id),
                references,
                parts,
                ..Content::default()
            };
            let id = drafts::create(tx, &found.account_id, &content, now)?;
            drafts::thread_forward(tx, id)?;
            attach_kept(tx, id, &files, origin.as_deref())?;
            if let (Some(formatted), Some((_, ids))) = (&formatted, &html) {
                formatted.attach(tx, id, ids)?;
            }
            Ok(id)
        })
        .await
        .map_err(conflict)?
        .value;
    view(state, id, by_person).await
}

/// "Send again": a new draft saying what a stored message said, to the same
/// people, from the address it went from (the default one when that is not
/// the account's any more), with its files, in its conversation. Nothing is
/// added: its signature is already in it.
pub(crate) async fn again(state: &State, params: MessageRef, by_person: bool) -> Result<Value, RpcError> {
    let (message, source) = crate::mail::load(state, params.id).await?;
    let mailbox_id = message.mailbox_id;
    let original = headers::parse(&source);
    let formatted = regards_core::html::quotable(&source);
    let (text, files) = text_and_files(state, source).await?;
    let origin = (!by_person).then(|| copied_from(params.id));
    let now = now_ms();
    let id = state
        .store
        .write(move |tx| {
            let mailbox = mailboxes::get(tx, mailbox_id)?
                .ok_or_else(|| StoreError::Conflict("the folder no longer exists".into()))?;
            let account = accounts::get(tx, &mailbox.account_id)?
                .ok_or_else(|| StoreError::Conflict("the message's account no longer exists".into()))?;
            let from: Vec<&str> = original
                .from
                .iter()
                .filter_map(|person| person.address.as_deref())
                .collect();
            let identity = match identities::for_addresses(tx, &account.id, &from)? {
                Some(found) => found,
                None => identity_of(tx, &account, None)?,
            };
            let content = Content {
                to: original.to,
                cc: original.cc,
                bcc: original.bcc,
                subject: original.subject,
                body: text,
                in_reply_to: original.in_reply_to.first().cloned(),
                references: original.references,
                identity_id: stored(&identity),
                html: formatted,
                ..Content::default()
            };
            let id = drafts::create(tx, &account.id, &content, now)?;
            attach_kept(tx, id, &files, origin.as_deref())?;
            Ok(id)
        })
        .await
        .map_err(conflict)?
        .value;
    view(state, id, by_person).await
}

/// Make a new draft of `content`, with the pictures of its formatted
/// signature, if it has one.
async fn store_new(
    state: &State,
    account_id: String,
    content: Content,
    signature: Option<(Formatted, PictureIds)>,
    by_person: bool,
) -> Result<Value, RpcError> {
    let now = now_ms();
    let id = state
        .store
        .write(move |tx| {
            let id = drafts::create(tx, &account_id, &content, now)?;
            if let Some((formatted, ids)) = &signature {
                formatted.attach(tx, id, ids)?;
            }
            Ok(id)
        })
        .await
        .map_err(conflict)?
        .value;
    view(state, id, by_person).await
}

pub(crate) async fn get(state: &State, params: DraftRef, by_person: bool) -> Result<Value, RpcError> {
    view(state, params.id, by_person).await
}

/// `draft.check`: what to ask about before it goes (plan §5.9).
pub(crate) async fn check(state: &State, params: DraftRef) -> Result<Value, RpcError> {
    let id = params.id;
    let found = state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            Ok(Some((draft, drafts::attachments(conn, id)?.len())))
        })
        .await
        .map_err(crate::session::internal)?;
    let (draft, attachments) = found.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    let recipients = draft
        .to
        .iter()
        .chain(&draft.cc)
        .chain(&draft.bcc)
        .filter(|person| {
            person
                .address
                .as_deref()
                .is_some_and(|address| !address.trim().is_empty())
        })
        .count();
    Ok(json!(DraftCheckResult {
        checks: compose::send_checks(recipients, &draft.subject, &draft.body, attachments),
    }))
}

/// The drafts of the account asked for, or all; `scope` (an agent's): of these accounts only.
pub(crate) async fn list(
    state: &State,
    params: DraftListParams,
    scope: Option<Vec<String>>,
    by_person: bool,
) -> Result<Value, RpcError> {
    let account_id = params.account_id;
    let drafts = state
        .store
        .read(move |conn| {
            let accounts: HashMap<String, accounts::Account> = accounts::list(conn)?
                .into_iter()
                .map(|account| (account.id.clone(), account))
                .collect();
            let mut drafts = Vec::new();
            for draft in drafts::list(conn, account_id.as_deref())? {
                if scope.as_ref().is_some_and(|open| !open.contains(&draft.account_id)) {
                    continue;
                }
                let Some(account) = accounts.get(&draft.account_id) else {
                    continue;
                };
                let identity = identity_of(conn, account, draft.identity_id)?;
                let files = drafts::attachments(conn, draft.id)?;
                let offer = if by_person { offered(conn, &draft)? } else { None };
                drafts.push(draft_view(draft, &identity, files, offer, by_person));
            }
            Ok(drafts)
        })
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(DraftListResult { drafts }))
}

/// Autosave: the whole of what the draft says.
pub(crate) async fn update(state: &State, params: DraftUpdateParams, by_person: bool) -> Result<Value, RpcError> {
    check_content(&params.to, &params.cc, &params.bcc, &params.body)?;
    if params.html.as_ref().is_some_and(|html| html.len() > MAX_BODY) {
        return Err(RpcError::new(codes::TOO_LARGE, "the message text is too long"));
    }
    // What an agent writes loses the characters that hide words (ADR-0023 §4).
    let mut params = params;
    if !by_person {
        params.subject = invisible::strip(&params.subject);
        params.body = invisible::strip(&params.body);
        for people in [&mut params.to, &mut params.cc, &mut params.bcc] {
            clean_people(people);
        }
        // The whole text comes back: what the draft had (a forwarded
        // message, the person's own spacing) may stay as it was.
        let id = params.id;
        let before = state
            .store
            .read(move |conn| Ok(drafts::get(conn, id)?.map(|draft| draft.body)))
            .await
            .map_err(crate::session::internal)?
            .unwrap_or_default();
        check_new_blank(&before, &params.body)?;
    }
    // Formatted text is sanitised here, once, and its plain version derived from it.
    let (body, html) = match &params.html {
        Some(written) => {
            let clean = regards_core::html::sanitize_outgoing(written);
            (regards_core::html::to_text(&clean), Some(clean))
        }
        None => (params.body.clone(), None),
    };
    // Plain text (an agent's edit, the whole of it) that keeps a formatted
    // signature's text keeps the signature formatted.
    let formatted = match html {
        Some(_) => None,
        None => {
            let signature = signature_in_text(state, params.id, body.clone()).await?;
            keep_formatted(state, signature).await?
        }
    };
    let id = params.id;
    let now = now_ms();
    state
        .store
        .write(move |tx| {
            let html = match (html, &formatted) {
                (Some(html), _) => Some(html),
                (None, Some(formatted)) => {
                    let kept = drafts::attachments(tx, id)?;
                    match formatted.draft_html(&kept, |own| compose::signed_html(&body, &formatted.text, own)) {
                        Some((html, ids)) => {
                            formatted.attach(tx, id, &ids)?;
                            Some(html)
                        }
                        None => None,
                    }
                }
                (None, None) => None,
            };
            let edit = Edit {
                to: &params.to,
                cc: &params.cc,
                bcc: &params.bcc,
                subject: &params.subject,
                body: &body,
                html: html.as_deref(),
            };
            drafts::update(tx, params.id, &edit, now)?;
            // An image taken out of the text goes from the draft too, once
            // it has been there a while.
            drafts::drop_unused_images(tx, params.id, html.as_deref(), now - IMAGE_GRACE_MS)?;
            Ok(())
        })
        .await
        .map_err(conflict)?;
    view(state, id, by_person).await
}

/// The formatted signature draft `id`'s plain text `text` holds, among
/// those its account's addresses use, the longest first: what an agent able
/// to edit the draft can read (ADR-0021).
async fn signature_in_text(state: &State, id: i64, text: String) -> Result<Option<signatures::Signature>, RpcError> {
    state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            let used: HashSet<i64> = identities::list(conn, &draft.account_id)?
                .into_iter()
                .filter_map(|identity| identity.signature_id)
                .collect();
            let mut formatted: Vec<signatures::Signature> = signatures::list(conn)?
                .into_iter()
                .filter(|signature| signature.html.is_some() && used.contains(&signature.id))
                .collect();
            formatted.sort_by_key(|signature| std::cmp::Reverse(signature.body.len()));
            Ok(formatted
                .into_iter()
                .find(|signature| compose::holds_signature(&text, &signature.body)))
        })
        .await
        .map_err(crate::session::internal)
}

/// `draft.delete`. What it said and its files are kept for a while, so the
/// deletion can be undone (`undo` in the answer); the files' bytes stay in
/// the blob store meanwhile.
pub(crate) async fn delete(state: &State, params: DraftRef) -> Result<Value, RpcError> {
    let (id, now) = (params.id, now_ms());
    let undo = state
        .store
        .write(move |tx| {
            let Some(kept) = keep_draft(tx, id)? else {
                return Ok(None);
            };
            if !drafts::delete(tx, id)? {
                return Ok(None);
            }
            crate::actions::record_draft_undo(tx, "Deleted a draft", kept, now).map(Some)
        })
        .await
        .map_err(conflict)?
        .value
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    Ok(json!({ "deleted": true, "undo": undo }))
}

/// A draft as it is, to make it again if its deletion is undone; `None` if there is none.
fn keep_draft(tx: &Transaction<'_>, id: i64) -> Result<Option<KeptDraft>, StoreError> {
    let Some(draft) = drafts::get(tx, id)? else {
        return Ok(None);
    };
    let attached = drafts::attachments(tx, id)?;
    let origins = attached.iter().map(|file| file.agent_origin.clone()).collect();
    let files = attached
        .into_iter()
        .map(|file| (file.blob_hash, file.name, file.mime, file.size, file.content_id))
        .collect();
    let threaded_forward = drafts::is_threaded_forward(tx, id)?;
    Ok(Some(KeptDraft {
        threaded_forward,
        account_id: draft.account_id,
        to: draft.to,
        cc: draft.cc,
        bcc: draft.bcc,
        subject: draft.subject,
        body: draft.body,
        html: draft.html,
        in_reply_to: draft.in_reply_to,
        references: draft.references,
        replying_to: draft.replying_to,
        identity_id: draft.identity_id,
        offer_identity_id: draft.offer_identity_id,
        files,
        origins,
        parts: draft.parts,
    }))
}

/// A deleted draft as it was, to make it again when its deletion is undone.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct KeptDraft {
    account_id: String,
    to: Vec<Person>,
    cc: Vec<Person>,
    bcc: Vec<Person>,
    subject: String,
    body: String,
    html: Option<String>,
    in_reply_to: Option<String>,
    references: Vec<String>,
    replying_to: Option<i64>,
    identity_id: Option<i64>,
    /// Kept so an undone deletion still offers the switch.
    #[serde(default)]
    offer_identity_id: Option<i64>,
    /// A forward still in its original's conversation.
    threaded_forward: bool,
    /// Blob, name, type, size, and Content-ID for an image in the text.
    files: Vec<(String, String, String, u64, Option<String>)>,
    /// For each file, where from when an agent added it: still flagged once
    /// the draft is back (ADR-0023 §9).
    #[serde(default)]
    origins: Vec<Option<String>>,
    /// What it was made of (ADR-0023 §5).
    #[serde(default)]
    parts: Option<String>,
}

/// Make a deleted draft again (a new id); `None` if its account has gone since.
pub(crate) fn restore_draft(tx: &Transaction<'_>, kept: &KeptDraft, now: i64) -> Result<Option<i64>, StoreError> {
    if accounts::get(tx, &kept.account_id)?.is_none() {
        return Ok(None);
    }
    // An identity or answered message deleted since is left out.
    let identity_id = match kept.identity_id {
        Some(id) => identities::get(tx, id)?.map(|identity| identity.id),
        None => None,
    };
    let replying_to = match kept.replying_to {
        Some(id) => messages::get(tx, id)?.map(|message| message.id),
        None => None,
    };
    let content = Content {
        to: kept.to.clone(),
        cc: kept.cc.clone(),
        bcc: kept.bcc.clone(),
        subject: kept.subject.clone(),
        body: kept.body.clone(),
        html: kept.html.clone(),
        in_reply_to: kept.in_reply_to.clone(),
        references: kept.references.clone(),
        replying_to,
        identity_id,
        offer_identity_id: kept.offer_identity_id,
        parts: kept.parts.clone(),
    };
    let id = drafts::create(tx, &kept.account_id, &content, now)?;
    if kept.threaded_forward {
        drafts::thread_forward(tx, id)?;
    }
    for (at, (hash, name, mime, size, content_id)) in kept.files.iter().enumerate() {
        let file = (hash.as_str(), name.as_str(), mime.as_str(), *size);
        match (content_id, kept.origins.get(at).cloned().flatten()) {
            (Some(cid), _) => drafts::attach_inline(tx, id, file, cid)?,
            (None, Some(origin)) => drafts::attach_by_agent(tx, id, file, &origin, false)?,
            (None, None) => drafts::attach(tx, id, hash, name, mime, *size)?,
        };
    }
    Ok(Some(id))
}

/// Attach a file the user chose. The daemon reads it once into `blobs/`;
/// after that the draft no longer depends on the file.
pub(crate) async fn attach_file(state: &State, params: DraftAttachFileParams) -> Result<Value, RpcError> {
    let path = std::path::PathBuf::from(&params.path);
    if !path.is_absolute() {
        return Err(RpcError::new(codes::INVALID_PARAMS, "give the file's full path"));
    }
    let draft_id = params.draft_id;
    let current: u64 = state
        .store
        .read(move |conn| Ok(drafts::attachments(conn, draft_id)?.iter().map(|a| a.size).sum()))
        .await
        .map_err(crate::session::internal)?;
    let blobs = state.blobs.clone();
    let read = tokio::task::spawn_blocking(move || -> Result<(String, String, u64), RpcError> {
        let metadata = std::fs::metadata(&path)
            .map_err(|error| RpcError::new(codes::NOT_FOUND, format!("cannot open the file: {error}")))?;
        if !metadata.is_file() {
            return Err(RpcError::new(codes::INVALID_PARAMS, "that is not a file"));
        }
        if current + metadata.len() > MAX_ATTACHMENTS {
            return Err(RpcError::new(
                codes::TOO_LARGE,
                format!(
                    "attachments are limited to {} MB per message, which most mail servers accept",
                    MAX_ATTACHMENTS / 1024 / 1024
                ),
            ));
        }
        let data = std::fs::read(&path)
            .map_err(|error| RpcError::new(codes::NOT_FOUND, format!("cannot read the file: {error}")))?;
        let hash = blobs.put(&data).map_err(crate::session::internal)?;
        let name = compose::file_name(
            &path
                .file_name()
                .map(|n| n.to_string_lossy().into_owned())
                .unwrap_or_default(),
        );
        Ok((hash, name, data.len() as u64))
    })
    .await
    .map_err(crate::session::internal)??;
    let (hash, name, size) = read;
    let mime = compose::guess_mime(&name).to_owned();
    if params.inline {
        check_image(state, draft_id, &mime, size).await?;
        let content_id = new_content_id();
        state
            .store
            .write(move |tx| drafts::attach_inline(tx, draft_id, (&hash, &name, &mime, size), &content_id))
            .await
            .map_err(conflict)?;
    } else {
        state
            .store
            .write(move |tx| drafts::attach(tx, draft_id, &hash, &name, &mime, size))
            .await
            .map_err(conflict)?;
    }
    view(state, draft_id, true).await
}

/// An image for the text: of a kind mail shows, and not too big.
async fn check_image(state: &State, draft_id: i64, mime: &str, size: u64) -> Result<(), RpcError> {
    if !IMAGE_TYPES.contains(&mime) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "only PNG, JPEG, GIF and WebP images go in the text; attach other files beside it",
        ));
    }
    if size > MAX_IMAGE {
        return Err(RpcError::new(
            codes::TOO_LARGE,
            format!(
                "an image in the text can be at most {} MB; attach it instead",
                MAX_IMAGE / 1024 / 1024
            ),
        ));
    }
    let (images, all): (u64, u64) = state
        .store
        .read(move |conn| {
            let files = drafts::attachments(conn, draft_id)?;
            let images = files.iter().filter(|f| f.content_id.is_some()).map(|f| f.size).sum();
            Ok((images, files.iter().map(|f| f.size).sum()))
        })
        .await
        .map_err(crate::session::internal)?;
    if images + size > MAX_IMAGES || all + size > MAX_ATTACHMENTS {
        return Err(RpcError::new(
            codes::TOO_LARGE,
            format!(
                "the images in a message's text can be {} MB in all; attach the rest instead",
                MAX_IMAGES / 1024 / 1024
            ),
        ));
    }
    Ok(())
}

fn new_content_id() -> String {
    format!("{}@regards", accounts::new_id())
}

/// Put an image in a draft's text, from its bytes (pasted, say).
pub(crate) async fn attach_image(state: &State, params: DraftAttachImageParams) -> Result<Value, RpcError> {
    // Base64 is a third larger than what it carries.
    if params.data.len() as u64 > MAX_IMAGE / 3 * 4 + 8 {
        return Err(RpcError::new(
            codes::TOO_LARGE,
            format!(
                "an image in the text can be at most {} MB; attach it instead",
                MAX_IMAGE / 1024 / 1024
            ),
        ));
    }
    let data = regards_core::encoding::base64_decode(&params.data)
        .ok_or_else(|| RpcError::new(codes::INVALID_PARAMS, "the image is not base64"))?;
    let (draft_id, mime) = (params.draft_id, params.mime.to_ascii_lowercase());
    check_image(state, draft_id, &mime, data.len() as u64).await?;
    let blobs = state.blobs.clone();
    let size = data.len() as u64;
    let hash = tokio::task::spawn_blocking(move || blobs.put(&data))
        .await
        .map_err(crate::session::internal)?
        .map_err(crate::session::internal)?;
    let (name, content_id) = (compose::file_name(&params.name), new_content_id());
    let cid = content_id.clone();
    state
        .store
        .write(move |tx| drafts::attach_inline(tx, draft_id, (&hash, &name, &mime, size), &cid))
        .await
        .map_err(conflict)?;
    let draft = view(state, draft_id, true).await?;
    Ok(json!({ "content_id": content_id, "draft": draft }))
}

/// The images in a draft's text, to show while writing.
pub(crate) async fn images(state: &State, params: DraftRef) -> Result<Value, RpcError> {
    let id = params.id;
    let files = state
        .store
        .read(move |conn| {
            if drafts::get(conn, id)?.is_none() {
                return Ok(None);
            }
            Ok(Some(drafts::attachments(conn, id)?))
        })
        .await
        .map_err(crate::session::internal)?
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    let mut images = Vec::new();
    for file in files {
        let Some(content_id) = file.content_id else { continue };
        let blobs = state.blobs.clone();
        let hash = file.blob_hash.clone();
        let data = tokio::task::spawn_blocking(move || blobs.get(&hash))
            .await
            .map_err(crate::session::internal)?
            .map_err(crate::session::internal)?;
        // A missing blob: the image is gone; the editor shows it broken.
        if let Some(data) = data {
            images.push(DraftImage {
                content_id,
                mime: file.mime,
                data: regards_core::encoding::base64(&data),
            });
        }
    }
    Ok(json!(DraftImagesResult { images }))
}

pub(crate) async fn detach(state: &State, params: DraftDetachParams) -> Result<Value, RpcError> {
    let (draft_id, attachment_id) = (params.draft_id, params.attachment_id);
    let removed = state
        .store
        .write(move |tx| drafts::detach(tx, draft_id, attachment_id))
        .await
        .map_err(conflict)?
        .value;
    if !removed {
        return Err(RpcError::new(codes::NOT_FOUND, "no such attachment"));
    }
    view(state, draft_id, true).await
}

/// Send later: further ahead than this is surely a mistake (seconds read as
/// milliseconds, say).
const MAX_SEND_AHEAD_MS: i64 = 5 * 366 * 24 * 3600 * 1000;

/// Freeze the draft's exact bytes into the outbox. It goes once the undo
/// window is over, or at `send_at`; until then [`undo`] takes it back.
pub(crate) async fn send(state: &Arc<State>, params: DraftSendParams) -> Result<Value, RpcError> {
    send_unchanged(state, params, None).await
}

/// [`send`], only if the draft is still at `version` (an approved hold:
/// what the person saw is what goes).
pub(crate) async fn send_unchanged(
    state: &Arc<State>,
    params: DraftSendParams,
    version: Option<i64>,
) -> Result<Value, RpcError> {
    let undo_seconds = params.undo_seconds.unwrap_or(DEFAULT_UNDO_SECONDS);
    if undo_seconds > MAX_UNDO_SECONDS {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("undo_seconds must be 0 to {MAX_UNDO_SECONDS}"),
        ));
    }
    queue_send(state, params, version, undo_seconds, false).await
}

/// An agent's send from an account that lets it go after an undo window
/// (ADR-0012 §3): it waits `window` seconds, which the person is told of
/// and can call it back in, then goes. The agent cannot call it back.
pub(crate) async fn send_for_agent(
    state: &Arc<State>,
    params: DraftSendParams,
    window: u32,
) -> Result<Value, RpcError> {
    queue_send(state, params, None, window, true).await
}

/// Agents' sends that go without approval, per account and hour; past them,
/// a send waits for approval again.
const AGENT_SENDS_PER_HOUR: u32 = 20;

/// The undo window an agent's send of `draft_id` goes with, or `None`: it
/// waits for approval (the default, past [`AGENT_SENDS_PER_HOUR`], or the
/// same message asked again within a day).
pub(crate) async fn agent_send_window(state: &State, draft_id: i64) -> Result<Option<u32>, RpcError> {
    let now = now_ms();
    state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, draft_id)? else {
                return Ok(None);
            };
            window_for(conn, &draft, now)
        })
        .await
        .map_err(crate::session::internal)
}

/// [`agent_send_window`] of a draft as it is now. Asked once to answer the
/// agent, and again in the transaction that queues the message: in between,
/// another of the agent's connections may have changed the draft, or sent.
fn window_for(conn: &rusqlite::Connection, draft: &Draft, now: i64) -> Result<Option<u32>, StoreError> {
    let Some(window) = accounts::agent_send_window(conn, &draft.account_id)? else {
        return Ok(None);
    };
    // The draft's account, which may be another than when it was asked.
    if accounts::agent_access_of(conn, &draft.account_id)?.is_none_or(|(_, access)| access < Access::Send) {
        return Ok(None);
    }
    // A file an agent added: the person sees it first (ADR-0023 §9).
    if drafts::has_agent_files(conn, draft.id)? {
        return Ok(None);
    }
    // The same message asked again within a day: the person looks first.
    let since = now - agent_sends::REPEAT_WITHIN_MS;
    let fingerprint = agent_sends::fingerprint(draft);
    if agent_sends::same_before(conn, &draft.account_id, &fingerprint, since, None)?.is_some() {
        return Ok(None);
    }
    let sent = notices::count_since(conn, &draft.account_id, Kind::AgentSending, now - 3_600_000)?;
    Ok((sent < AGENT_SENDS_PER_HOUR).then_some(window))
}

/// Freeze the draft into the outbox, to go after `undo_seconds`; `agent`:
/// the person is told an agent's message is on its way.
async fn queue_send(
    state: &Arc<State>,
    params: DraftSendParams,
    version: Option<i64>,
    undo_seconds: u32,
    agent: bool,
) -> Result<Value, RpcError> {
    let (id, send_at, remind_at) = (params.id, params.send_at, params.remind_at);
    let now = now_ms();
    if let Some(at) = send_at {
        check_send_at(at, now)?;
    }
    if remind_at.is_some_and(|at| at <= send_at.unwrap_or(now)) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "a reminder must come after the message goes",
        ));
    }
    let undo_until = now + i64::from(undo_seconds) * 1000;
    let (seen_version, files) = draft_files(state, id).await?;
    if version.is_some_and(|version| version != seen_version) {
        return Err(RpcError::new(
            codes::CONFLICT,
            "the draft changed after it was held for approval, so it was not sent; it needs asking again",
        ));
    }
    let outbox_id = state
        .store
        .write(move |tx| {
            let (draft, account, identity) = unchanged_draft(tx, id, seen_version)?;
            if draft.sending {
                return Err(StoreError::Conflict("this message is already being sent".into()));
            }
            if agent {
                if window_for(tx, &draft, now)?.is_none() {
                    return Err(StoreError::Conflict(
                        "the draft or what agents may send changed meanwhile, so it was not sent; ask again".into(),
                    ));
                }
                // Kept, so that the same message asked again waits for the person.
                agent_sends::record(tx, &draft.account_id, &agent_sends::fingerprint(&draft), now, None)?;
            }
            // Dated for when it goes, so a scheduled one does not arrive looking old.
            let message_id = compose::new_message_id(&identity.email);
            let outgoing = outgoing(&draft, &identity, files, message_id, send_at.unwrap_or(now));
            let mime = outgoing
                .build()
                .map_err(|error| StoreError::Conflict(error.to_string()))?;
            let entry = NewEntry {
                account_id: account.id.clone(),
                draft_id: Some(draft.id),
                message_id: outgoing.message_id.clone(),
                subject: draft.subject.clone(),
                recipients: draft.to.iter().chain(&draft.cc).chain(&draft.bcc).cloned().collect(),
                envelope_from: identity.email.clone(),
                envelope_to: outgoing.recipients(),
                mime,
                undo_until,
                send_at,
                answering: draft.replying_to,
                executor: executor_for(&account, send_at),
                // Its undo window was the agent's due, or the person approved its hold.
                by_agent: agent || version.is_some(),
            };
            let queued = outbox::queue(tx, &entry, now)?;
            // Keyed by the new Message-ID, so it applies to the copy in Sent.
            if remind_at.is_some() {
                marks::set(tx, &account.id, &entry.message_id, Mark::Remind, remind_at)?;
            }
            if agent {
                let notice = NewNotice {
                    account_id: Some(account.id.clone()),
                    kind: Kind::AgentSending,
                    message_id: None,
                    outbox_id: Some(queued),
                    people: entry.recipients.clone(),
                    subject: entry.subject.clone(),
                };
                notices::add(tx, &notice, now)?;
            }
            Ok(queued)
        })
        .await
        .map_err(conflict)?
        .value;
    state.outbox.wake();
    if remind_at.is_some() {
        state.scheduler.wake();
    }
    Ok(json!(DraftSendResult {
        outbox_id,
        undo_until,
        send_at,
        executor: Executor::Device,
        needs_this_computer: Executor::Device.needs_this_computer(),
    }))
}

/// Who sends a message (plan §5.7): in 1.0, always this device. From 1.1 a
/// remote executor the person has set up (the provider's own scheduled
/// delivery, a Send Service) is picked here for a scheduled message, and
/// handed the frozen bytes once they are queued.
fn executor_for(_account: &accounts::Account, _send_at: Option<i64>) -> Executor {
    Executor::Device
}

/// Send a scheduled or held message at another time, or now. Its draft is
/// frozen, so the bytes are built again from it only to date them for when
/// they go; the Message-ID stays.
pub(crate) async fn reschedule(state: &Arc<State>, params: OutboxRescheduleParams) -> Result<Value, RpcError> {
    let (id, send_at) = (params.id, params.send_at);
    let now = now_ms();
    if let Some(at) = send_at {
        check_send_at(at, now)?;
    }
    let too_late = || RpcError::new(codes::CONFLICT, "too late: the message is being sent or has gone");
    let entry = state
        .store
        .read(move |conn| outbox::get(conn, id))
        .await
        .map_err(crate::session::internal)?
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such message in the outbox"))?;
    if !matches!(entry.state, EntryState::Queued | EntryState::Held) {
        return Err(too_late());
    }
    let draft_id = entry.draft_id.ok_or_else(too_late)?;
    let (seen_version, files) = draft_files(state, draft_id).await?;
    let message_id = entry.message_id;
    let moved = state
        .store
        .write(move |tx| {
            let (draft, _, identity) = unchanged_draft(tx, draft_id, seen_version)?;
            let mime = outgoing(&draft, &identity, files, message_id, send_at.unwrap_or(now))
                .build()
                .map_err(|error| StoreError::Conflict(error.to_string()))?;
            outbox::reschedule(tx, id, send_at, &mime, now)
        })
        .await
        .map_err(conflict)?
        .value;
    if !moved {
        return Err(too_late());
    }
    state.outbox.wake();
    Ok(json!({ "rescheduled": true }))
}

/// A file kept for a draft: its blob, name, type and size.
pub(crate) type KeptFile = (String, String, String, u64);

/// Put kept files on a draft; `origin`: an agent's action put them there.
fn attach_kept(tx: &Transaction<'_>, id: i64, files: &[KeptFile], origin: Option<&str>) -> Result<(), StoreError> {
    for (hash, name, mime, size) in files {
        match origin {
            Some(origin) => drafts::attach_by_agent(tx, id, (hash, name, mime, *size), origin, false)?,
            None => drafts::attach(tx, id, hash, name, mime, *size)?,
        };
    }
    Ok(())
}

/// A message's text, and its files kept in blobs/ like attached ones (up to
/// the usual limit), for a draft made from it (a forward, a draft picked up).
pub(crate) async fn text_and_files(state: &State, source: Vec<u8>) -> Result<(String, Vec<KeptFile>), RpcError> {
    let blobs = state.blobs.clone();
    tokio::task::spawn_blocking(move || -> std::io::Result<_> {
        let text = regards_core::body::parse(&source).text;
        let mut total = 0u64;
        let mut kept = Vec::new();
        for file in regards_core::body::files(&source) {
            total += file.data.len() as u64;
            if total > MAX_ATTACHMENTS {
                break;
            }
            let hash = blobs.put(&file.data)?;
            kept.push((hash, compose::file_name(&file.name), file.mime, file.data.len() as u64));
        }
        Ok((text, kept))
    })
    .await
    .map_err(crate::session::internal)?
    .map_err(crate::session::internal)
}

/// The copy of a draft for the server's Drafts folder (plan §5.9): its
/// account, the version it holds and its bytes, with the Message-ID all its
/// copies carry. `None` if the draft went or is being sent.
pub(crate) async fn draft_copy(state: &State, id: i64) -> Result<Option<(String, i64, Vec<u8>)>, RpcError> {
    let (version, files) = match draft_files(state, id).await {
        Ok(found) => found,
        Err(error) if error.code == codes::NOT_FOUND => return Ok(None),
        Err(error) => return Err(error),
    };
    let built = state
        .store
        .write(move |tx| {
            let Some(draft) = drafts::get(tx, id)? else {
                return Ok(None);
            };
            if draft.sending || draft.updated_at != version {
                return Ok(None); // Changed since the files were read: next time.
            }
            // Not before the person approves a file an agent added (ADR-0023 §9).
            if drafts::has_agent_files(tx, id)? {
                return Ok(None);
            }
            let account =
                accounts::get(tx, &draft.account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let identity = identity_of(tx, &account, draft.identity_id)?;
            let message_id =
                regards_store::draft_sync::message_id(tx, id, || compose::new_message_id(&identity.email))?
                    .ok_or_else(|| StoreError::Conflict("no such draft".into()))?;
            let mime = outgoing(&draft, &identity, files, message_id, draft.updated_at)
                .build_draft()
                .map_err(|error| StoreError::Conflict(error.to_string()))?;
            Ok(Some((account.id, version, mime)))
        })
        .await
        .map_err(conflict)?
        .value;
    Ok(built)
}

/// `draft.html` (`ui` only): the draft's formatted version as the message it
/// would send shows it, for the card on which the person approves an agent's
/// send (ADR-0023 §11). The message is built as sending builds it, then
/// rendered as the reading pane renders received mail: what is shown is what
/// goes, not what the composer can hold. Only the pictures in the text are
/// read, and nobody is addressed: the files beside the text and the headers
/// change nothing shown, and an address the send would refuse does not hide
/// the text.
pub(crate) async fn html(state: &State, params: DraftHtmlParams) -> Result<Value, RpcError> {
    let DraftHtmlParams { id, link_prefix } = params;
    if link_prefix
        .as_ref()
        .is_some_and(|prefix| prefix.len() > crate::mail::MAX_LINK_PREFIX)
    {
        return Err(RpcError::new(codes::INVALID_PARAMS, "link_prefix is too long"));
    }
    let found = state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            let account = accounts::get(conn, &draft.account_id)?
                .ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let identity = identity_of(conn, &account, draft.identity_id)?;
            let pictures: Vec<_> = drafts::attachments(conn, id)?
                .into_iter()
                .filter(|attachment| attachment.content_id.is_some())
                .collect();
            Ok(Some((draft, identity, pictures)))
        })
        .await
        .map_err(conflict)?;
    let (draft, identity, pictures) = found.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    if draft.html.is_none() {
        return Err(RpcError::new(codes::NOT_FOUND, "this draft has no formatted version"));
    }
    let mut files = Vec::with_capacity(pictures.len());
    for picture in pictures {
        let blobs = state.blobs.clone();
        let hash = picture.blob_hash.clone();
        let data = tokio::task::spawn_blocking(move || blobs.get(&hash))
            .await
            .map_err(crate::session::internal)?
            .map_err(crate::session::internal)?;
        // A picture whose bytes are gone shows as missing here; sending says so.
        if let Some(data) = data {
            files.push(compose::Attachment {
                name: picture.name,
                mime: picture.mime,
                data,
                content_id: picture.content_id,
            });
        }
    }
    let mut message = outgoing(
        &draft,
        &identity,
        files,
        compose::new_message_id(&identity.email),
        draft.updated_at,
    );
    message.to.clear();
    message.cc.clear();
    message.bcc.clear();
    let rendered = tokio::task::spawn_blocking(move || {
        let raw = message.build_draft().map_err(|error| error.to_string())?;
        // Links as they go: tracking parameters are the recipient's to clean.
        Ok::<_, String>(regards_core::html::render_with(
            &raw,
            false,
            link_prefix.as_deref(),
            false,
        ))
    })
    .await
    .map_err(crate::session::internal)?
    .map_err(|error| RpcError::new(codes::CONFLICT, error))?
    .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "this draft has no formatted version"))?;
    Ok(json!(MessageHtml {
        html: rendered.html,
        blocked_remote: rendered.blocked_remote,
    }))
}

fn check_send_at(at: i64, now: i64) -> Result<(), RpcError> {
    if at <= now {
        return Err(RpcError::new(codes::INVALID_PARAMS, "that time has passed"));
    }
    if at - now > MAX_SEND_AHEAD_MS {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "send_at is more than five years ahead; it is Unix time in milliseconds",
        ));
    }
    Ok(())
}

/// A draft's version and files, read before the write so the writer does not
/// wait on the disk.
async fn draft_files(state: &State, id: i64) -> Result<(i64, Vec<compose::Attachment>), RpcError> {
    let listed = state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            Ok(Some((draft.updated_at, drafts::attachments(conn, id)?)))
        })
        .await
        .map_err(crate::session::internal)?;
    let (version, listed) = listed.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    let mut files = Vec::with_capacity(listed.len());
    for attachment in listed {
        let blobs = state.blobs.clone();
        let hash = attachment.blob_hash.clone();
        let data = tokio::task::spawn_blocking(move || blobs.get(&hash))
            .await
            .map_err(crate::session::internal)?
            .map_err(crate::session::internal)?
            .ok_or_else(|| {
                RpcError::new(
                    codes::CONFLICT,
                    format!("the attached file {} is missing; attach it again", attachment.name),
                )
            })?;
        files.push(compose::Attachment {
            name: attachment.name,
            mime: attachment.mime,
            data,
            content_id: attachment.content_id,
        });
    }
    Ok((version, files))
}

/// The draft, its account and who it goes out from, if the draft is as it
/// was when its files were read: what is frozen must be what was shown.
fn unchanged_draft(
    tx: &Transaction<'_>,
    id: i64,
    seen_version: i64,
) -> Result<(Draft, accounts::Account, Identity), StoreError> {
    let draft = drafts::get(tx, id)?.ok_or_else(|| StoreError::Conflict("no such draft".into()))?;
    if draft.updated_at != seen_version {
        return Err(StoreError::Conflict(
            "the draft changed while it was being sent; send it again".into(),
        ));
    }
    let account =
        accounts::get(tx, &draft.account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
    let identity = identity_of(tx, &account, draft.identity_id)?;
    Ok((draft, account, identity))
}

fn outgoing(
    draft: &Draft,
    identity: &Identity,
    attachments: Vec<compose::Attachment>,
    message_id: String,
    date: i64,
) -> Outgoing {
    Outgoing {
        attachments,
        from: sender(identity),
        to: draft.to.clone(),
        cc: draft.cc.clone(),
        bcc: draft.bcc.clone(),
        subject: draft.subject.clone(),
        text: draft.body.clone(),
        html: draft.html.clone(),
        message_id,
        in_reply_to: draft.in_reply_to.clone(),
        references: draft.references.clone(),
        date,
        calendar: None,
    }
}

pub(crate) async fn outbox_list(state: &State) -> Result<Value, RpcError> {
    let entries = state.store.read(outbox::list).await.map_err(crate::session::internal)?;
    Ok(json!(OutboxListResult {
        entries: entries.into_iter().map(|entry| listed(state, entry)).collect(),
    }))
}

/// An entry as the Outbox, and the conversation it answers, show it.
pub(crate) fn listed(state: &State, entry: Entry) -> OutboxEntryView {
    // Tried, and its account is signed out: it goes once signed in again.
    let waiting =
        entry.state == EntryState::Queued && entry.attempts > 0 && state.oauth.needs_sign_in(&entry.account_id);
    OutboxEntryView {
        waiting_for_sign_in: waiting,
        ..entry_view(entry)
    }
}

/// Undo send, or "edit" after a failure: the entry goes, the draft stays,
/// and so does no reminder: sending it again gives it a new Message-ID.
pub(crate) async fn undo(state: &State, params: OutboxRef) -> Result<Value, RpcError> {
    let id = params.id;
    let taken = state
        .store
        // On the disk before the person is told: it must not go out after a power cut.
        .write_durable(move |tx| {
            let entry = outbox::get(tx, id)?;
            let taken = outbox::take_back(tx, id)?;
            if let (Some(_), Some(entry)) = (taken, entry) {
                marks::set(tx, &entry.account_id, &entry.message_id, Mark::Remind, None)?;
            }
            Ok(taken)
        })
        .await
        .map_err(crate::session::internal)?
        .value;
    let Some(draft_id) = taken else {
        return Err(RpcError::new(
            codes::CONFLICT,
            "too late: the message is being sent or has gone",
        ));
    };
    Ok(json!(OutboxUndoResult { draft_id }))
}

pub(crate) async fn send_again(state: &State, params: OutboxRef) -> Result<Value, RpcError> {
    let id = params.id;
    let now = now_ms();
    let queued = state
        .store
        .write(move |tx| outbox::send_again(tx, id, now))
        .await
        .map_err(crate::session::internal)?
        .value;
    if !queued {
        return Err(RpcError::new(
            codes::CONFLICT,
            "only failed or uncertain messages can be sent again",
        ));
    }
    state.outbox.wake();
    Ok(json!({ "queued": true }))
}

/// `outbox.copy_again`: try once more to put a sent message's copy in Sent,
/// after the server kept refusing it. The message is not sent again.
pub(crate) async fn copy_again(state: &State, params: OutboxRef) -> Result<Value, RpcError> {
    let (id, now) = (params.id, now_ms());
    let again = state
        .store
        .write(move |tx| outbox::copy_again(tx, id, now))
        .await
        .map_err(crate::session::internal)?
        .value;
    if !again {
        return Err(RpcError::new(
            codes::CONFLICT,
            "only a sent message whose copy could not be saved in Sent can be copied again",
        ));
    }
    state.outbox.wake();
    Ok(json!({ "queued": true }))
}

/// `outbox.dismiss`: forget a failed or uncertain message, or a sent one
/// whose copy could not be saved in Sent. A failed one's draft is kept for a
/// while, so Undo (`undo` in the answer) brings it back to Drafts; one that
/// did go out ("It was sent", or no copy in Sent) has none.
pub(crate) async fn dismiss(state: &State, params: OutboxRef) -> Result<Value, RpcError> {
    let (id, now) = (params.id, now_ms());
    let dismissed = state
        .store
        .write(move |tx| {
            let kept = match outbox::get(tx, id)? {
                Some(entry) if entry.state == outbox::State::Failed => match entry.draft_id {
                    Some(draft) => keep_draft(tx, draft)?,
                    None => None,
                },
                _ => None,
            };
            if !outbox::dismiss(tx, id)? {
                return Ok(None);
            }
            let undo = match kept {
                Some(kept) => Some(crate::actions::record_draft_undo(
                    tx,
                    "Discarded a message that was not sent",
                    kept,
                    now,
                )?),
                None => None,
            };
            Ok(Some(undo))
        })
        .await
        .map_err(crate::session::internal)?
        .value;
    let Some(undo) = dismissed else {
        return Err(RpcError::new(
            codes::CONFLICT,
            "only failed or uncertain messages, or sent ones not saved in Sent, can be dismissed",
        ));
    };
    Ok(json!({ "dismissed": true, "undo": undo }))
}

pub(crate) async fn view(state: &State, id: i64, by_person: bool) -> Result<Value, RpcError> {
    let found = state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            let Some(account) = accounts::get(conn, &draft.account_id)? else {
                return Ok(None);
            };
            let identity = identity_of(conn, &account, draft.identity_id)?;
            let files = drafts::attachments(conn, id)?;
            let offer = if by_person { offered(conn, &draft)? } else { None };
            Ok(Some(draft_view(draft, &identity, files, offer, by_person)))
        })
        .await
        .map_err(crate::session::internal)?;
    let view = found.ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    Ok(json!(view))
}

/// The identity of another account the composer is offered, if the draft
/// still carries one. Computed only for the person's app (`by_person`): an
/// agent gets neither the switch nor the offer (ADR-0012), by never seeing
/// one rather than by having it taken out after the fact.
fn offered(conn: &rusqlite::Connection, draft: &Draft) -> Result<Option<DraftOffer>, StoreError> {
    let Some(id) = draft.offer_identity_id else {
        return Ok(None);
    };
    let Some(identity) = identities::get(conn, id)? else {
        return Ok(None);
    };
    Ok(Some(DraftOffer {
        identity_id: identity.id,
        account_id: identity.account_id.clone(),
        from: sender(&identity),
    }))
}

/// Who an account's messages come from: its name (when it is not just the address) and address.
/// Who an identity's messages come from: its name (when it is not just the address) and address.
fn sender(identity: &Identity) -> Person {
    Person {
        name: Some(identity.name.clone()).filter(|name| name != &identity.email && !name.trim().is_empty()),
        address: Some(identity.email.clone()),
    }
}

/// A message that is no draft (an answer to an invitation): from `identity`
/// to `to`, in reply to `in_reply_to`, carrying the iCalendar `calendar`.
pub(crate) fn outgoing_from(
    identity: &Identity,
    to: Vec<Person>,
    subject: String,
    text: String,
    in_reply_to: Option<String>,
    date: i64,
    calendar: String,
) -> Outgoing {
    Outgoing {
        from: sender(identity),
        to,
        cc: Vec::new(),
        bcc: Vec::new(),
        subject,
        text,
        message_id: compose::new_message_id(&identity.email),
        references: in_reply_to.iter().cloned().collect(),
        in_reply_to,
        date,
        html: None,
        attachments: Vec::new(),
        calendar: Some(calendar),
    }
}

/// Who a draft of `account` goes out from: identity `id` if it is one of the
/// account's, else its default. An account always has one; the account
/// itself stands in otherwise.
/// A formatted signature on its way into a draft (ADR-0021): its text, as
/// the draft's plain text holds it, its HTML (pictures embedded, as
/// signatures keep them), and its pictures, their bytes already kept, to
/// become the draft's own images.
struct Formatted {
    text: String,
    html: String,
    pictures: Vec<KeptPicture>,
}

/// One of a formatted signature's pictures, its bytes in the blob store.
struct KeptPicture {
    hash: String,
    mime: String,
    size: u64,
}

/// The Content-ID each of a formatted signature's pictures goes by in a
/// draft, and whether it is still to be attached.
type PictureIds = Vec<(String, bool)>;

impl Formatted {
    /// The draft's HTML that `build` makes from this signature's, its
    /// pictures shown by Content-ID: those of a picture the draft already
    /// has (`kept`, the same bytes), new ones for the rest. `None` when
    /// `build` finds no place for it.
    fn draft_html(
        &self,
        kept: &[drafts::Attachment],
        build: impl FnOnce(&str) -> Option<String>,
    ) -> Option<(String, PictureIds)> {
        let ids: PictureIds = self
            .pictures
            .iter()
            .map(|picture| {
                kept.iter()
                    .find(|file| file.blob_hash == picture.hash)
                    .and_then(|file| file.content_id.clone())
                    .map_or_else(|| (new_content_id(), true), |id| (id, false))
            })
            .collect();
        let content_ids: Vec<String> = ids.iter().map(|(id, _)| id.clone()).collect();
        build(&regards_core::html::with_own_pictures(&self.html, &content_ids)).map(|html| (html, ids))
    }

    /// Attach to draft `id` the pictures `ids` says are still to be.
    fn attach(&self, tx: &Transaction<'_>, id: i64, ids: &PictureIds) -> Result<(), StoreError> {
        for (n, (picture, (content_id, new))) in self.pictures.iter().zip(ids).enumerate() {
            if *new {
                let kind = picture.mime.strip_prefix("image/").unwrap_or("png");
                let name = format!("signature-{}.{kind}", n + 1);
                drafts::attach_inline(tx, id, (&picture.hash, &name, &picture.mime, picture.size), content_id)?;
            }
        }
        Ok(())
    }
}

/// The signature `identity` adds, if it is formatted.
fn formatted_of(conn: &rusqlite::Connection, identity: &Identity) -> Result<Option<signatures::Signature>, StoreError> {
    let Some(id) = identity.signature_id else {
        return Ok(None);
    };
    Ok(signatures::get(conn, id)?.filter(|signature| signature.html.is_some()))
}

/// `signature`, formatted, ready to go into a draft: its pictures' bytes
/// kept. `None` for none, or a plain one.
async fn keep_formatted(
    state: &State,
    signature: Option<signatures::Signature>,
) -> Result<Option<Formatted>, RpcError> {
    let Some(signatures::Signature {
        body, html: Some(html), ..
    }) = signature
    else {
        return Ok(None);
    };
    let embedded = regards_core::html::embedded_pictures(&html);
    let blobs = state.blobs.clone();
    let pictures = tokio::task::spawn_blocking(move || {
        embedded
            .into_iter()
            .map(|picture| {
                Ok(KeptPicture {
                    hash: blobs.put(&picture.data)?,
                    size: picture.data.len() as u64,
                    mime: picture.mime,
                })
            })
            .collect::<std::io::Result<Vec<_>>>()
    })
    .await
    .map_err(crate::session::internal)?
    .map_err(crate::session::internal)?;
    Ok(Some(Formatted {
        text: body,
        html,
        pictures,
    }))
}

/// A new draft's formatted version, and the Content-IDs of its signature's
/// pictures: `text` as paragraphs, or `quote` (a reply's or forward's
/// formatted original) under `above`; the formatted signature shown
/// formatted where the text holds it. `None` for plain text: no formatted
/// original, no formatted signature.
fn new_html(
    text: &str,
    above: &str,
    formatted: Option<&Formatted>,
    quote: Option<&dyn Fn(&str) -> String>,
) -> Option<(String, PictureIds)> {
    let signed = formatted.and_then(|formatted| {
        formatted.draft_html(&[], |own| match quote {
            Some(quote) => compose::signed_html(above, &formatted.text, own).map(|above| quote(&above)),
            None => compose::signed_html(text, &formatted.text, own),
        })
    });
    signed.or_else(|| quote.map(|quote| (quote(&compose::text_to_html(above)), Vec::new())))
}

/// What was written as Markdown (ADR-0023), made the composer's HTML.
#[derive(Default)]
struct Words {
    /// Sanitised, as all that is written is.
    html: String,
    /// Its plain text ([`regards_core::plain`]).
    text: String,
}

/// What goes under the words and the signature of a draft written in
/// Markdown.
enum Below<'a> {
    Nothing,
    /// A reply's quote or a forwarded message, plain: shown as the composer
    /// shows plain text.
    Text(&'a str),
    /// The formatted quote or forwarded message, made around what is above it.
    Formatted(&'a dyn Fn(&str) -> String),
}

/// `markdown`, if given, made [`Words`]: refused with `plain` text too (a
/// call gives one or the other), too long or too complex a text, or a
/// picture, which can show only a file of the draft's own.
fn markdown_words(markdown: Option<&str>, plain: &str) -> Result<Option<Words>, RpcError> {
    let Some(markdown) = markdown else {
        return Ok(None);
    };
    if !plain.is_empty() {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "give the text as plain text or as Markdown, not both",
        ));
    }
    if markdown.len() > MAX_BODY {
        return Err(RpcError::new(codes::TOO_LARGE, "the message text is too long"));
    }
    let rendered = regards_core::markdown::to_html(markdown, |_| None);
    if let Some(name) = rendered.missing_pictures.first() {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("a picture can show only a file attached to the draft, and \"{name}\" is not one"),
        ));
    }
    if regards_core::html::too_complex(&rendered.html) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            "that text's formatting is too complex",
        ));
    }
    let html = regards_core::html::sanitize_outgoing(&rendered.html);
    let text = regards_core::html::to_text(&html);
    check_blank_lines(&text)?;
    Ok(Some(Words { html, text }))
}

/// What an agent writes holds no tall stretch that shows nothing: the
/// words below one would be out of sight of the person approving
/// (ADR-0023 §4).
fn check_blank_lines(text: &str) -> Result<(), RpcError> {
    check_new_blank("", text)
}

/// What an agent writes back over `old` adds no tall stretch that shows
/// nothing; those `old` had may stay.
fn check_new_blank(old: &str, new: &str) -> Result<(), RpcError> {
    match invisible::new_blank_stretch(old, new) {
        None => Ok(()),
        Some(tall) => Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!(
                "the text has a stretch {tall} empty lines tall that shows nothing, which would hide what \
                 follows it: at most {}",
                invisible::MAX_BLANK_LINES
            ),
        )),
    }
}

/// People as an agent writes them: without the characters that hide
/// words, in names and addresses (ADR-0023 §4). The send card shows them.
/// A name that shows nothing goes, so that the address shows instead.
fn clean_people(people: &mut [Person]) {
    for person in people {
        for part in [&mut person.name, &mut person.address].into_iter().flatten() {
            *part = invisible::strip(part);
        }
        if person.name.as_deref().is_some_and(invisible::shows_nothing) {
            person.name = None;
        }
    }
}

/// The people of a mail an agent answers or forwards, cleaned the same way:
/// its sender wrote their names, which go into the draft's recipients and
/// the line above the quote.
fn clean_headers(original: &mut headers::Headers) {
    clean_people(original.from.as_mut_slice());
    for people in [
        &mut original.to,
        &mut original.cc,
        &mut original.reply_to,
        &mut original.bcc,
    ] {
        clean_people(people);
    }
}

impl Words {
    /// A new draft's formatted version: these words, the signature under
    /// them (`signature`, its text; `formatted` when it has formatting),
    /// then `below`. With the Content-IDs of the signature's pictures.
    fn with(&self, signature: &str, formatted: Option<&Formatted>, below: Below<'_>) -> (String, PictureIds) {
        let signed =
            formatted.and_then(|formatted| formatted.draft_html(&[], |own| Some(format!("{}{own}", self.html))));
        let (above, ids) = signed.unwrap_or_else(|| {
            let signature = signature.trim();
            let signature = if signature.is_empty() {
                String::new()
            } else {
                compose::text_to_html(signature)
            };
            (format!("{}{signature}", self.html), Vec::new())
        });
        let html = match below {
            Below::Nothing => above,
            Below::Text(text) if text.trim().is_empty() => above,
            // Its first line that says something on: blank lines above it
            // are the gap a plain body keeps, which paragraphs make here.
            Below::Text(text) => format!(
                "{above}{}",
                compose::text_to_html(text.trim_start_matches(['\n', '\r']))
            ),
            Below::Formatted(around) => around(&above),
        };
        (html, ids)
    }
}

/// What a draft was made of (ADR-0023 §5), kept with it as JSON: what went
/// below its words, to tell them apart later whatever the person's editor
/// does to the markup, and what that was.
#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
struct Parts {
    /// The text of the signature and the quote or forwarded message below
    /// the words ([`regards_core::plain`]); empty for none.
    #[serde(default)]
    below: String,
    /// How many blocks that took ([`regards_core::blocks::split`]).
    #[serde(default)]
    blocks: usize,
    /// The signature's name.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    signature: Option<String>,
    /// Who wrote the message quoted below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    quoting: Option<Person>,
    /// Who wrote the message forwarded below.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    forwarding: Option<Person>,
    /// The line heading the quote or the forwarded message ("On … wrote:").
    #[serde(default, skip_serializing_if = "Option::is_none")]
    header: Option<String>,
}

impl Parts {
    /// `named` with the text and the blocks of what goes below a new
    /// draft's words, as JSON for [`Content::parts`].
    fn record(signature: &str, formatted: Option<&Formatted>, below: Below<'_>, named: Parts) -> Option<String> {
        let (html, _) = Words::default().with(signature, formatted, below);
        let parts = Parts {
            below: regards_core::plain::from_html(&html),
            blocks: regards_core::blocks::split(&html).len(),
            ..named
        };
        serde_json::to_string(&parts).ok()
    }
}

/// The first line of `text` that says something.
fn first_line(text: &str) -> Option<String> {
    text.lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .map(str::to_owned)
}

/// The name of the signature `identity` adds, if any.
fn signature_name_of(conn: &rusqlite::Connection, identity: &Identity) -> Result<Option<String>, StoreError> {
    let Some(id) = identity.signature_id else {
        return Ok(None);
    };
    Ok(signatures::get(conn, id)?.map(|signature| signature.name))
}

/// A draft's formatted text in its blocks, and where what was below its
/// words when it was made starts among them, with what that was. All of it
/// is words when that is not there any more: the person changed it.
fn draft_blocks<'a>(html: &'a str, parts: Option<&str>) -> (Vec<&'a str>, usize, Option<Parts>) {
    let blocks = regards_core::blocks::split(html);
    let parts: Option<Parts> = parts.and_then(|json| serde_json::from_str(json).ok());
    let start = parts
        .as_ref()
        .and_then(|parts| regards_core::blocks::tail_start(&blocks, &parts.below, parts.blocks));
    match start {
        Some(start) => (blocks, start, parts),
        None => {
            let end = blocks.len();
            (blocks, end, None)
        }
    }
}

/// A draft's own pictures, each by the name an agent reads it by and its
/// address in the HTML (`cid:`): its file's name, numbered when two share one.
struct Pictures(Vec<(String, String)>);

impl Pictures {
    fn of(files: &[drafts::Attachment]) -> Self {
        let mut named: Vec<(String, String)> = Vec::new();
        for file in files {
            let Some(content_id) = &file.content_id else {
                continue;
            };
            let mut name = file.name.clone();
            let mut n = 1;
            while named.iter().any(|(taken, _)| *taken == name) {
                n += 1;
                name = match file.name.rsplit_once('.') {
                    Some((stem, kind)) if !stem.is_empty() => format!("{stem} ({n}).{kind}"),
                    _ => format!("{} ({n})", file.name),
                };
            }
            named.push((name, format!("cid:{content_id}")));
        }
        Self(named)
    }

    fn name(&self, address: &str) -> Option<String> {
        self.0
            .iter()
            .find(|(_, at)| at == address)
            .map(|(name, _)| name.clone())
    }

    fn address(&self, name: &str) -> Option<String> {
        self.0.iter().find(|(named, _)| named == name).map(|(_, at)| at.clone())
    }
}

/// A draft as an agent reads it (ADR-0023 §7): its words as Markdown, and
/// what stays below them, if that is still there.
fn agent_reading(draft: &Draft, files: &[drafts::Attachment]) -> (String, Option<DraftKept>) {
    let html = draft.html.clone().unwrap_or_else(|| compose::text_to_html(&draft.body));
    let (blocks, start, parts) = draft_blocks(&html, draft.parts.as_deref());
    let pictures = Pictures::of(files);
    let markdown = regards_core::markdown::from_html(&blocks[..start].concat(), |address| pictures.name(address));
    let kept = parts.map(|parts| DraftKept {
        signature: parts.signature,
        quoting: parts.quoting,
        forwarding: parts.forwarding,
    });
    (markdown, kept)
}

/// `draft.revise` (ADR-0023 §6): only what is given changes. New words, as
/// Markdown, replace those above the signature and the quote, which stay as
/// they are; a block said as it was keeps its HTML exactly.
pub(crate) async fn revise(state: &State, params: DraftReviseParams, by_person: bool) -> Result<Value, RpcError> {
    if params
        .markdown
        .as_ref()
        .is_some_and(|markdown| markdown.len() > MAX_BODY)
    {
        return Err(RpcError::new(codes::TOO_LARGE, "the message text is too long"));
    }
    let id = params.id;
    let (draft, files, identity) = state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            let Some(account) = accounts::get(conn, &draft.account_id)? else {
                return Ok(None);
            };
            let identity = identity_of(conn, &account, draft.identity_id)?;
            let files = drafts::attachments(conn, id)?;
            Ok(Some((draft, files, identity)))
        })
        .await
        .map_err(crate::session::internal)?
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such draft"))?;
    let changed = || {
        RpcError::new(
            codes::CONFLICT,
            "the draft has changed since it was read: read it again",
        )
    };
    if params.if_unchanged_since.is_some_and(|since| since != draft.updated_at) {
        return Err(changed());
    }
    let mut to = params.to.unwrap_or_else(|| draft.to.clone());
    let mut cc = params.cc.unwrap_or_else(|| draft.cc.clone());
    let mut bcc = params.bcc.unwrap_or_else(|| draft.bcc.clone());
    if !by_person {
        for people in [&mut to, &mut cc, &mut bcc] {
            clean_people(people);
        }
    }
    let mut subject = params.subject.unwrap_or_else(|| draft.subject.clone());
    // What an agent writes loses the characters that hide words (ADR-0023 §4).
    if !by_person {
        subject = invisible::strip(&subject);
    }
    let (body, html) = match params.markdown.as_deref() {
        None => (draft.body.clone(), draft.html.clone()),
        Some(written) => {
            let current = draft.html.clone().unwrap_or_else(|| compose::text_to_html(&draft.body));
            let (blocks, start, parts) = draft_blocks(&current, draft.parts.as_deref());
            let pictures = Pictures::of(&files);
            let words = regards_core::markdown::revise(
                &blocks[..start].concat(),
                written,
                |address| pictures.name(address),
                |name| pictures.address(name),
            );
            if let Some(name) = words.missing_pictures.first() {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    format!("a picture can show only a file attached to the draft, and \"{name}\" is not one"),
                ));
            }
            let text = regards_core::plain::from_html(&words.html);
            check_new_blank(&regards_core::plain::from_html(&blocks[..start].concat()), &text)?;
            // What stays below is not written again above it.
            if let Some(parts) = &parts {
                if !identity.signature.trim().is_empty() && compose::holds_signature(&text, &identity.signature) {
                    return Err(RpcError::new(
                        codes::INVALID_PARAMS,
                        "the signature stays below the words: leave it out of them",
                    ));
                }
                if parts
                    .header
                    .as_ref()
                    .is_some_and(|header| text.contains(header.as_str()))
                {
                    return Err(RpcError::new(
                        codes::INVALID_PARAMS,
                        "the quoted or forwarded message stays below the words: leave it out of them",
                    ));
                }
            }
            let html = format!("{}{}", words.html, blocks[start..].concat());
            if html.len() > MAX_BODY {
                return Err(RpcError::new(codes::TOO_LARGE, "the message text is too long"));
            }
            if regards_core::html::too_complex(&html) {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "that text's formatting is too complex",
                ));
            }
            let html = regards_core::html::sanitize_outgoing(&html);
            (regards_core::html::to_text(&html), Some(html))
        }
    };
    check_content(&to, &cc, &bcc, &body)?;
    let (since, now) = (draft.updated_at, now_ms());
    let written = state
        .store
        .write(move |tx| {
            // Changed meanwhile: what was revised is not what is there now.
            if drafts::get(tx, id)?.is_none_or(|current| current.updated_at != since) {
                return Ok(false);
            }
            let edit = Edit {
                to: &to,
                cc: &cc,
                bcc: &bcc,
                subject: &subject,
                body: &body,
                html: html.as_deref(),
            };
            drafts::update(tx, id, &edit, now)?;
            drafts::drop_unused_images(tx, id, html.as_deref(), now - IMAGE_GRACE_MS)?;
            Ok(true)
        })
        .await
        .map_err(conflict)?
        .value;
    if !written {
        return Err(changed());
    }
    view(state, id, by_person).await
}

pub(crate) fn identity_of(
    conn: &rusqlite::Connection,
    account: &accounts::Account,
    id: Option<i64>,
) -> Result<Identity, StoreError> {
    if let Some(id) = id
        && let Some(found) = identities::get(conn, id)?.filter(|i| i.account_id == account.id)
    {
        return Ok(found);
    }
    if let Some(found) = identities::default_for(conn, &account.id)? {
        return Ok(found);
    }
    Ok(Identity {
        id: 0,
        account_id: account.id.clone(),
        name: account.display_name.clone(),
        email: account.email.clone(),
        signature_id: None,
        signature: String::new(),
        voice: String::new(),
        voice_on: false,
        is_default: true,
    })
}

/// The identity to record on a draft: none for the stand-in.
fn stored(identity: &Identity) -> Option<i64> {
    (identity.id != 0).then_some(identity.id)
}

/// Send a draft from another identity: of its account, or of another
/// account, where the draft then moves (with its copy on the server). A
/// plain-text draft's signature is swapped; a formatted one keeps its text.
pub(crate) async fn set_from(state: &State, params: DraftSetFromParams, by_person: bool) -> Result<Value, RpcError> {
    let (id, identity_id, now) = (params.id, params.identity_id, now_ms());
    state
        .store
        .write(move |tx| {
            let draft = drafts::get(tx, id)?.ok_or_else(|| StoreError::Conflict("no such draft".into()))?;
            let account =
                accounts::get(tx, &draft.account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let new = identities::get(tx, identity_id)?.ok_or_else(|| StoreError::Conflict(NO_SUCH_ADDRESS.into()))?;
            let old = identity_of(tx, &account, draft.identity_id)?;
            let body = if draft.html.is_some() {
                draft.body.clone()
            } else {
                compose::swap_signature(&draft.body, &old.signature, &new.signature)
            };
            if new.account_id == account.id {
                drafts::set_identity(tx, id, new.id, &body, now)?;
            } else {
                drafts::move_to(tx, id, &new.account_id, new.id, &body, now)?;
            }
            // The address it now goes from is out of the recipients: a reply
            // all may keep it there (the offer keeps the address it was
            // written to), and nobody writes to themselves. Read again after
            // the move, which took the old account's automatic copy out and
            // put the new one's in: those are the recipients now.
            let moved = drafts::get(tx, id)?.ok_or_else(|| StoreError::Conflict("no such draft".into()))?;
            let (to, mut cc) = without_address(&moved.to, &moved.cc, &new.email);
            // Unless the new account's own setting copies that very address:
            // the person asked for it, so it stays.
            if moved
                .auto_copy
                .added
                .as_ref()
                .is_some_and(|copy| copy.kind == CopyKind::Cc && copy.address.eq_ignore_ascii_case(&new.email))
            {
                cc = moved.cc.clone();
            }
            if to.len() != moved.to.len() || cc.len() != moved.cc.len() {
                let edit = Edit {
                    to: &to,
                    cc: &cc,
                    bcc: &moved.bcc,
                    subject: &moved.subject,
                    body: &moved.body,
                    html: moved.html.as_deref(),
                };
                drafts::update(tx, id, &edit, now)?;
            }
            Ok(())
        })
        .await
        .map_err(conflict)?;
    view(state, id, by_person).await
}

/// `to` and `cc` without `address` (compared without its case).
fn without_address(to: &[Person], cc: &[Person], address: &str) -> (Vec<Person>, Vec<Person>) {
    let is_it = |person: &Person| {
        person
            .address
            .as_deref()
            .is_some_and(|found| found.eq_ignore_ascii_case(address))
    };
    (
        to.iter().filter(|p| !is_it(p)).cloned().collect(),
        cc.iter().filter(|p| !is_it(p)).cloned().collect(),
    )
}

const NO_SUCH_ADDRESS: &str = "there is no such address";

/// What [`set_from`] answers for an identity that does not exist.
pub(crate) fn no_such_address() -> RpcError {
    conflict(StoreError::Conflict(NO_SUCH_ADDRESS.into()))
}

/// The account an identity is of, if there is such an identity.
pub(crate) async fn identity_account(state: &State, identity_id: i64) -> Result<Option<String>, RpcError> {
    state
        .store
        .read(move |conn| Ok(identities::get(conn, identity_id)?.map(|identity| identity.account_id)))
        .await
        .map_err(crate::session::internal)
}

/// A draft as `draft.get` gives it: to an agent (not `by_person`), its
/// words as Markdown and what stays below them, not its HTML (ADR-0023 §7).
fn draft_view(
    draft: Draft,
    identity: &Identity,
    files: Vec<drafts::Attachment>,
    offer: Option<DraftOffer>,
    by_person: bool,
) -> DraftView {
    let (html, markdown, kept) = if by_person {
        (draft.html.clone(), None, None)
    } else {
        let (markdown, kept) = agent_reading(&draft, &files);
        (None, Some(markdown), kept)
    };
    DraftView {
        attachments: files
            .into_iter()
            .map(|file| DraftAttachment {
                id: file.id,
                name: file.name,
                mime: file.mime,
                size: file.size,
                content_id: file.content_id,
                agent: file.agent_origin.as_deref().map(origin_of),
            })
            .collect(),
        id: draft.id,
        account_id: draft.account_id,
        from: sender(identity),
        identity_id: stored(identity),
        to: draft.to,
        cc: draft.cc,
        bcc: draft.bcc,
        subject: draft.subject,
        body: draft.body,
        html,
        markdown,
        kept,
        replying_to: draft.replying_to,
        updated_at: draft.updated_at,
        sending: draft.sending,
        offer,
    }
}

/// Where a file an agent added came from, as stored. One that does not
/// read is still an agent's: an upload, of an origin it did not say.
fn origin_of(stored: &str) -> FileOrigin {
    serde_json::from_str(stored).unwrap_or(FileOrigin::Upload { said: None })
}

/// How a file an agent copied from a stored message is flagged.
fn copied_from(message_id: i64) -> String {
    serde_json::to_string(&FileOrigin::Message { message_id }).expect("an origin always serializes")
}

fn entry_view(entry: Entry) -> OutboxEntryView {
    OutboxEntryView {
        id: entry.id,
        account_id: entry.account_id,
        draft_id: entry.draft_id,
        subject: entry.subject,
        recipients: entry.recipients,
        state: match entry.state {
            EntryState::Queued => OutboxState::Queued,
            EntryState::Held => OutboxState::Held,
            EntryState::HandedOff => OutboxState::HandedOff,
            // Sent entries are not listed; a sending one shows as sending.
            EntryState::Sending | EntryState::Sent => OutboxState::Sending,
            EntryState::CopyFailed => OutboxState::CopyFailed,
            EntryState::Failed => OutboxState::Failed,
            EntryState::Uncertain => OutboxState::Uncertain,
        },
        undo_until: entry.undo_until,
        send_at: entry.send_at,
        next_attempt_at: entry.next_attempt_at,
        attempts: entry.attempts,
        last_error: entry.last_error,
        executor: entry.executor,
        needs_this_computer: entry.executor.needs_this_computer(),
        waiting_for_sign_in: false,
        by_agent: entry.by_agent,
    }
}

fn check_content(to: &[Person], cc: &[Person], bcc: &[Person], body: &str) -> Result<(), RpcError> {
    if to.len() + cc.len() + bcc.len() > MAX_RECIPIENTS {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("at most {MAX_RECIPIENTS} recipients"),
        ));
    }
    if body.len() > MAX_BODY {
        return Err(RpcError::new(codes::TOO_LARGE, "the message text is too long"));
    }
    Ok(())
}

pub(crate) fn conflict(error: StoreError) -> RpcError {
    match error {
        StoreError::Conflict(message) => RpcError::new(codes::CONFLICT, message),
        other => crate::session::internal(other),
    }
}

pub(crate) fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use regards_core::paths::DataDirs;
    use regards_store::Store;
    use regards_store::accounts::{AuthKind, NewAccount, Security, Server};

    /// Two accounts, as when mail written to the second's identity is
    /// forwarded into the first's mailbox: the first holds the mail, the
    /// second owns the address.
    async fn forwarded_accounts() -> (tempfile::TempDir, Store, String, String) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        let mut ids = Vec::new();
        for email in ["ada@example.test", "me@qq.test"] {
            let account = accounts::new_id();
            let a = account.clone();
            let email = email.to_owned();
            store
                .write(move |tx| {
                    let server = Server {
                        host: "h".into(),
                        port: 993,
                        security: Security::Tls,
                    };
                    accounts::insert(
                        tx,
                        NewAccount {
                            id: a,
                            display_name: "Ada Lovelace".into(),
                            email,
                            auth_kind: AuthKind::Password,
                            username: "ada".into(),
                            secret_key: "k".into(),
                            imap: server.clone(),
                            smtp: server,
                            imap_capabilities: vec![],
                        },
                    )
                })
                .await
                .unwrap();
            ids.push(account);
        }
        let [inbox, forwarded] = [ids[0].clone(), ids[1].clone()];
        (temp, store, inbox, forwarded)
    }

    /// Declare that mail written to `email` arrives in `holding`'s mailbox.
    async fn declare_route(store: &Store, holding: &str, other: &str, email: &str) {
        store
            .write({
                let holding = holding.to_owned();
                let other = other.to_owned();
                let email = email.to_owned();
                move |tx| {
                    let identity = identities::list(tx, &other)?
                        .into_iter()
                        .find(|identity| identity.email == email)
                        .expect("the account's own identity");
                    routes::add(tx, &holding, identity.id, now_ms())?;
                    Ok(())
                }
            })
            .await
            .unwrap();
    }

    /// Who answers a mail in `holding`'s mailbox whose sender wrote it to
    /// `sender`, and whose delivery headers name `delivered` besides.
    async fn pick(
        store: &Store,
        holding: &str,
        sender: &[&str],
        delivered: &[&str],
        written_by: Option<&str>,
        by_person: bool,
    ) -> FromSelection {
        let owned = |addresses: &[&str]| addresses.iter().map(|a| a.to_string()).collect::<Vec<_>>();
        let written_to = WrittenTo {
            sender: owned(sender),
            delivered: owned(delivered),
        };
        store
            .read({
                let holding = holding.to_owned();
                let written_by = written_by.map(|a| a.to_owned());
                move |conn| {
                    let account = accounts::get(conn, &holding)?.expect("the account");
                    from_selection(conn, &account, &written_to, written_by.as_deref(), by_person)
                }
            })
            .await
            .unwrap()
    }

    #[test]
    fn a_formatted_signature_goes_above_a_reply_or_forward_formatted() {
        let formatted = Formatted {
            text: "Ada\nEngines Ltd".into(),
            html: "<p><b>Ada</b><br>Engines Ltd</p><p><img src=\"data:image/png;base64,iVBORw0KGgo=\" alt=\"\"></p>"
                .into(),
            pictures: vec![KeptPicture {
                hash: "logo".into(),
                mime: "image/png".into(),
                size: 8,
            }],
        };
        let above = compose::signature_block("Ada\nEngines Ltd");
        let body = format!("{above}\n\nOn Mon, Bob wrote:\n> Plans?");
        let quote = |above: &str| format!("{above}<blockquote type=\"cite\"><p><b>Plans?</b></p></blockquote>");

        // Formatted mail is quoted formatted, the signature above it formatted.
        let (html, ids) = new_html(&body, &above, Some(&formatted), Some(&quote)).unwrap();
        let [(cid, true)] = ids.as_slice() else {
            panic!("one picture to attach: {ids:?}")
        };
        assert_eq!(
            html,
            format!(
                "<p></p><p><b>Ada</b><br>Engines Ltd</p><p><img src=\"cid:{cid}\" alt=\"\"></p>\
                 <blockquote type=\"cite\"><p><b>Plans?</b></p></blockquote>"
            )
        );
        // Plain mail: the whole text as paragraphs, quote and all.
        let (html, _) = new_html(&body, &above, Some(&formatted), None).unwrap();
        assert!(
            html.starts_with("<p></p><p><b>Ada</b>")
                && html.ends_with("<p>On Mon, Bob wrote:</p><blockquote><p>Plans?</p></blockquote>"),
            "{html}"
        );
        // A picture the draft has already keeps its Content-ID.
        let kept = [drafts::Attachment {
            id: 1,
            blob_hash: "logo".into(),
            name: "signature-1.png".into(),
            mime: "image/png".into(),
            size: 8,
            content_id: Some("kept@regards".into()),
            agent_origin: None,
        }];
        let (html, ids) = formatted
            .draft_html(&kept, |own| compose::signed_html(&body, &formatted.text, own))
            .unwrap();
        assert_eq!(ids, [("kept@regards".to_owned(), false)]);
        assert!(html.contains("<img src=\"cid:kept@regards\""), "{html}");
        // No formatted signature: formatted mail as before, plain mail plain.
        let (html, ids) = new_html(&body, &above, None, Some(&quote)).unwrap();
        assert_eq!(
            (html.as_str(), ids.len()),
            (
                "<p></p><p>Ada<br>Engines Ltd</p><blockquote type=\"cite\"><p><b>Plans?</b></p></blockquote>",
                0
            )
        );
        assert_eq!(new_html(&body, &above, None, None), None);
    }

    #[tokio::test]
    async fn a_reply_to_a_declared_route_goes_out_from_there_without_asking() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // The person's app: the draft moves under the account written to.
        let found = pick(&store, &inbox, &["ME@QQ.test"], &[], None, true).await;
        assert_eq!(
            found.account_id, forwarded,
            "the draft goes under the account written to"
        );
        assert_eq!(found.identity.email, "me@qq.test");
        assert_eq!(found.offer, None, "declared: nothing to offer");

        // An agent answers from the mailbox's account, whatever is declared.
        let found = pick(&store, &inbox, &["me@qq.test"], &[], None, false).await;
        assert_eq!(found.account_id, inbox, "an agent stays where the mail is");
        assert_eq!(found.offer, None, "an agent is offered nothing");
    }

    #[tokio::test]
    async fn an_undeclared_match_is_only_offered_and_the_draft_stays() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;

        // The person's app: the draft stays where the mail is; the composer
        // is offered the identity the mail was written to.
        let found = pick(&store, &inbox, &["me@qq.test"], &[], None, true).await;
        assert_eq!(found.account_id, inbox, "header evidence never switches the account");
        assert_eq!(found.identity.email, "ada@example.test", "the mailbox's default");
        let offer = found.offer.expect("the switch is offered");
        assert_eq!(offer.email, "me@qq.test");
        assert_eq!(offer.account_id, forwarded);

        // A forged From at another of the person's addresses: offered too,
        // never taken.
        let found = pick(&store, &inbox, &["client@example.test"], &[], Some("me@qq.test"), true).await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.offer.expect("offered").email, "me@qq.test");

        // An agent is not even offered: which accounts the address belongs
        // to must not leak (ADR-0012).
        let found = pick(&store, &inbox, &["me@qq.test"], &[], None, false).await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.offer, None);
    }

    #[tokio::test]
    async fn a_follow_up_from_sent_stays_the_identity_it_went_from() {
        let (_temp, store, inbox, _forwarded) = forwarded_accounts().await;

        // Written by the mailbox's own identity, to others only.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &[],
            Some("ada@example.test"),
            true,
        )
        .await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");

        // The address nobody has: the mailbox's default all the same.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &[],
            Some("nobody@example.test"),
            true,
        )
        .await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");
    }

    #[tokio::test]
    async fn a_declared_route_beats_the_identity_the_mail_went_from() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // A self-addressed note, written from the holding account and
        // delivered into the other's mailbox, then forwarded back here: it
        // was written to the declared address, and the reply goes from it.
        let found = pick(&store, &inbox, &["me@qq.test"], &[], Some("ada@example.test"), true).await;
        assert_eq!(found.account_id, forwarded);
        assert_eq!(found.identity.email, "me@qq.test");
    }

    #[tokio::test]
    async fn a_declared_route_beats_the_address_the_mail_arrived_at() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // A mail forwarded in: written to the declared address, it arrived
        // at the mailbox's own (the delivery header). The declared pair, not
        // that header, says who it was for.
        let found = pick(&store, &inbox, &["me@qq.test"], &["ada@example.test"], None, true).await;
        assert_eq!(found.account_id, forwarded);
        assert_eq!(found.identity.email, "me@qq.test");
        assert_eq!(found.offer, None, "declared: nothing to offer");

        // Not written to it (a Bcc, a list), but a forwarder's header names
        // it: still before the mailbox's own address, on all it receives.
        let found = pick(
            &store,
            &inbox,
            &["list@example.test"],
            &["ada@example.test", "me@qq.test"],
            None,
            true,
        )
        .await;
        assert_eq!(found.identity.email, "me@qq.test");

        // Written only to the mailbox's own address: its identity answers.
        let found = pick(&store, &inbox, &["ada@example.test"], &["ada@example.test"], None, true).await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");

        // An agent stays where the mail is, whatever is declared.
        let found = pick(&store, &inbox, &["me@qq.test"], &["ada@example.test"], None, false).await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");
    }

    #[tokio::test]
    async fn written_to_two_of_the_person_s_addresses_the_sender_s_first_answers() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // To the mailbox's own address, with the declared one in Cc.
        let found = pick(
            &store,
            &inbox,
            &["ada@example.test", "me@qq.test"],
            &["ada@example.test"],
            None,
            true,
        )
        .await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");

        // To the declared address, with the mailbox's own in Cc.
        let found = pick(
            &store,
            &inbox,
            &["me@qq.test", "ada@example.test"],
            &["ada@example.test"],
            None,
            true,
        )
        .await;
        assert_eq!(found.account_id, forwarded);
        assert_eq!(found.identity.email, "me@qq.test");
    }

    #[test]
    fn switching_from_takes_its_own_address_out_of_the_recipients() {
        let who = |address: &str| Person {
            name: None,
            address: Some(address.to_owned()),
        };
        let to = vec![
            who("boss@example.test"),
            who("ME@QQ.test"),
            who("colleague@example.test"),
        ];
        let cc = vec![who("me@qq.TEST"), who("list@example.test")];
        let (to, cc) = without_address(&to, &cc, "me@qq.test");
        assert_eq!(
            to.into_iter().filter_map(|p| p.address).collect::<Vec<_>>(),
            vec!["boss@example.test", "colleague@example.test"],
            "the address it goes from is out, its case notwithstanding"
        );
        assert_eq!(
            cc.into_iter().filter_map(|p| p.address).collect::<Vec<_>>(),
            vec!["list@example.test"],
            "the same for Cc, whatever its case"
        );
        // Bcc is not part of the switch at all, so it stays as it was.
    }

    #[tokio::test]
    async fn the_mailbox_s_own_delivery_address_still_lets_the_offer_through() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;

        // Written to the other account's address and delivered here, where
        // the receiving server names the mailbox's own address, as Gmail does
        // on everything: the draft stays, the other address is offered.
        let found = pick(&store, &inbox, &["me@qq.test"], &["ada@example.test"], None, true).await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");
        let offer = found.offer.expect("the switch is offered");
        assert_eq!(offer.email, "me@qq.test");
        assert_eq!(offer.account_id, forwarded);

        // A copy of mail written from that address: offered as well.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &["ada@example.test"],
            Some("me@qq.test"),
            true,
        )
        .await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.offer.expect("offered").email, "me@qq.test");

        // Nothing of another account's: nothing offered, the mailbox's own
        // address least of all.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &["ada@example.test"],
            Some("client@example.test"),
            true,
        )
        .await;
        assert_eq!(found.identity.email, "ada@example.test");
        assert_eq!(found.offer, None);

        // An agent is offered nothing.
        let found = pick(&store, &inbox, &["me@qq.test"], &["ada@example.test"], None, false).await;
        assert_eq!(found.offer, None);
    }

    /// Who a reply all to mail in `holding`'s mailbox goes to, To and Cc:
    /// mail from `from` to `to`, delivered at `delivered`.
    async fn reply_all(
        store: &Store,
        holding: &str,
        from: &str,
        to: &[&str],
        delivered: &[&str],
    ) -> (Vec<String>, Vec<String>) {
        let who = |address: &str| Person {
            name: None,
            address: Some(address.to_owned()),
        };
        let from = who(from);
        let to: Vec<Person> = to.iter().map(|address| who(address)).collect();
        let written_to = WrittenTo {
            sender: to.iter().filter_map(|person| person.address.clone()).collect(),
            delivered: delivered.iter().map(|address| address.to_string()).collect(),
        };
        let holding = holding.to_owned();
        let (to, cc) = store
            .read(move |conn| {
                let account = accounts::get(conn, &holding)?.expect("the account");
                let found = from_selection(conn, &account, &written_to, from.address.as_deref(), true)?;
                let mine = not_answered(conn, &account, &found)?;
                let me: Vec<&str> = mine.iter().map(String::as_str).collect();
                Ok(compose::reply_recipients(Some(&from), &[], &to, &[], &me, true))
            })
            .await
            .unwrap();
        let addresses = |people: Vec<Person>| people.into_iter().filter_map(|p| p.address).collect::<Vec<_>>();
        (addresses(to), addresses(cc))
    }

    #[tokio::test]
    async fn a_reply_never_goes_to_the_address_offered() {
        let (_temp, store, inbox, _forwarded) = forwarded_accounts().await;

        // Written by someone to the other account's address and a colleague:
        // the reply all goes to them, not to the person's other address.
        let (to, cc) = reply_all(
            &store,
            &inbox,
            "client@example.test",
            &["me@qq.test", "colleague@example.test"],
            &["ada@example.test"],
        )
        .await;
        assert_eq!(to, ["client@example.test"]);
        assert_eq!(cc, ["colleague@example.test"]);

        // A copy of the person's own mail from that address (an Always copy
        // Bcc, forwarded here): the follow-up goes to whom it was written to,
        // not back to the person.
        let (to, cc) = reply_all(
            &store,
            &inbox,
            "me@qq.test",
            &["client@example.test"],
            &["ada@example.test"],
        )
        .await;
        assert_eq!(to, ["client@example.test"]);
        assert!(cc.is_empty(), "{cc:?}");
    }

    #[tokio::test]
    async fn a_copy_of_mail_i_sent_from_a_declared_pair_follows_from() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // An Always copy of mail the person sent from QQ, auto-forwarded
        // into Gmail: written from their declared identity to a colleague,
        // delivered at the mailbox's own address. `From` picks the pair
        // before that delivery header.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &["ada@example.test"],
            Some("ME@QQ.test"),
            true,
        )
        .await;
        assert_eq!(found.account_id, forwarded, "the draft goes under QQ");
        assert_eq!(found.identity.email, "me@qq.test");
        assert_eq!(found.offer, None, "declared: nothing to offer");

        // An agent never follows `From` and stays with the mail.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &["ada@example.test"],
            Some("me@qq.test"),
            false,
        )
        .await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");
        assert_eq!(found.offer, None);
    }

    #[tokio::test]
    async fn a_copy_with_my_own_address_in_cc_still_follows_from() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // To a colleague, Cc my own Gmail address, delivered there too: one
        // recipient is somebody else's, so `From` still wins over both the
        // mailbox's own address in Cc and the delivery header.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test", "ada@example.test"],
            &["ada@example.test"],
            Some("me@qq.test"),
            true,
        )
        .await;
        assert_eq!(found.account_id, forwarded);
        assert_eq!(found.identity.email, "me@qq.test");
    }

    #[tokio::test]
    async fn a_copy_from_an_alias_of_this_account_follows_the_alias() {
        let (_temp, store, inbox, _forwarded) = forwarded_accounts().await;
        let alias = "ada+alias@example.test";
        store
            .write({
                let inbox = inbox.clone();
                let alias = alias.to_owned();
                move |tx| {
                    identities::add(
                        tx,
                        &inbox,
                        &identities::Fields {
                            name: "Ada (alias)".into(),
                            email: alias,
                            signature_id: None,
                        },
                        now_ms(),
                    )?;
                    Ok(())
                }
            })
            .await
            .unwrap();

        // A copy sent from an alias of this account, delivered at its main
        // address: `From` is one of the account's own identities, so it wins
        // over the delivery header without any declared pair.
        let found = pick(
            &store,
            &inbox,
            &["client@example.test"],
            &["ada@example.test"],
            Some(alias),
            true,
        )
        .await;
        assert_eq!(found.account_id, inbox, "the alias is in the same account");
        assert_eq!(found.identity.email, alias);
        assert_eq!(found.offer, None);
    }

    #[tokio::test]
    async fn a_note_only_to_my_own_addresses_stays_answered_from_the_mailbox() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // Written from QQ to my own Gmail address only, and delivered there:
        // every recipient is mine, so this is not mail written to somebody
        // else. It stays ordinary received mail, answered from the mailbox.
        let found = pick(
            &store,
            &inbox,
            &["ada@example.test"],
            &["ada@example.test"],
            Some("me@qq.test"),
            true,
        )
        .await;
        assert_eq!(found.account_id, inbox);
        assert_eq!(found.identity.email, "ada@example.test");
    }

    #[tokio::test]
    async fn a_follow_up_from_a_declared_pair_goes_to_the_original_recipients() {
        let (_temp, store, inbox, forwarded) = forwarded_accounts().await;
        declare_route(&store, &inbox, &forwarded, "me@qq.test").await;

        // With the draft going out from QQ, the reply goes to whom the mail
        // was written, not back to the person's own QQ address.
        let (to, cc) = reply_all(
            &store,
            &inbox,
            "me@qq.test",
            &["client@example.test"],
            &["ada@example.test"],
        )
        .await;
        assert_eq!(to, ["client@example.test"]);
        assert!(cc.is_empty(), "{cc:?}");
    }
}
