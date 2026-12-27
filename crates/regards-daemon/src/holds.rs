//! Holds (ADR-0012 §3): what an agent asks that waits for the person.
//!
//! - **Held:** an agent's send (Send access), changing more messages at once
//!   than an agent may, deleting for good, a suggested voice, a note
//!   with a link, an address or bank details (ADR-0020), and a suggested
//!   signature (ADR-0021). The agent gets
//!   [`codes::HELD`] with the hold's id, and follows it with `hold.get`.
//! - **The person** is told (a notice), and approves or rejects it in the
//!   app; only the app decides. Approving runs the request as the agent
//!   made it: a send only if the draft is still as it was when held.
//! - **After a day** an undecided hold expires.

use crate::{State, actions, compose};
use regards_core::headers::Person;
use regards_ipc::protocol::{
    DraftSendParams, HeldChange, HeldMessage, HoldApproveParams, HoldListParams, HoldListResult, HoldReason, HoldRef,
    HoldRepeat, HoldStatus, HoldView, RpcError, SignatureSuggestParams, codes, methods,
};
use regards_store::audit::{self, Decision};
use regards_store::holds::{self, Hold, NewHold, Reason, Status};
use regards_store::notices::{self, Kind, NewNotice};
use regards_store::{StoreError, agent_sends, drafts, mailboxes, messages};
use serde_json::{Value, json};
use std::sync::Arc;

/// How long a hold waits for the person.
const HOLD_FOR_MS: i64 = 24 * 60 * 60 * 1000;
/// The most holds waiting at once: more would bury the person in requests.
const MAX_WAITING: u32 = 20;
const DEFAULT_PAGE: u32 = 50;
const MAX_PAGE: u32 = 200;

/// The agent request being held.
pub(crate) struct Asker<'a> {
    pub session: &'a str,
    pub client: &'a str,
    pub method: &'a str,
    pub params: &'a Value,
}

/// What a hold is about, as the person is told.
pub(crate) struct About {
    pub account_id: String,
    pub reason: Reason,
    pub description: String,
    /// For a send: the draft and its version.
    pub draft: Option<(i64, i64)>,
    /// For a change to messages: which.
    pub change: Option<HeldChange>,
    /// For a send: the message's fingerprint, to notice it asked twice.
    pub send: Option<String>,
    /// The notice's who and what.
    pub people: Vec<Person>,
    pub subject: String,
}

/// Hold an agent's request for the person; the answer the agent gets.
pub(crate) async fn hold(state: &State, asker: Asker<'_>, about: About) -> RpcError {
    let now = compose::now_ms();
    match state.store.read(move |conn| holds::waiting(conn, now)).await {
        Ok(waiting) if waiting >= MAX_WAITING => {
            return RpcError::new(
                codes::RATE_LIMITED,
                format!("{waiting} requests already wait for the person; ask again once they have decided some"),
            );
        }
        Ok(_) => {}
        Err(error) => return crate::session::internal(error),
    }
    let new = NewHold {
        created_at: now,
        expires_at: now + HOLD_FOR_MS,
        session: asker.session.to_owned(),
        client: asker.client.to_owned(),
        account_id: about.account_id.clone(),
        method: asker.method.to_owned(),
        params: asker.params.to_string(),
        description: about.description.clone(),
        reason: about.reason,
        draft: about.draft,
        about: about.change.map(|change| json!(change).to_string()),
    };
    let (send, send_account) = (about.send.clone(), about.account_id.clone());
    let notice = NewNotice {
        account_id: Some(about.account_id),
        kind: Kind::AgentAsks,
        message_id: None,
        outbox_id: None,
        people: about.people,
        subject: about.subject,
    };
    let held = state
        .store
        .write(move |tx| {
            let id = holds::add(tx, &new)?;
            notices::add(tx, &notice, now)?;
            if let Some(fingerprint) = &send {
                agent_sends::record(tx, &send_account, fingerprint, now, Some(id))?;
            }
            Ok(id)
        })
        .await;
    match held {
        Ok(committed) => {
            let expires_at = now + HOLD_FOR_MS;
            let mut error = RpcError::new(
                codes::HELD,
                format!(
                    "waiting for the person to approve it in Regards: {}. Follow it with hold.get.",
                    about.description
                ),
            );
            error.data = Some(json!({
                "hold_id": committed.value,
                "expires_at": expires_at,
                "description": about.description,
            }));
            error
        }
        Err(error) => crate::session::internal(error),
    }
}

/// Hold an agent's send: the person sees the draft as it is now, and only
/// that is sent on their approval.
pub(crate) async fn hold_send(state: &State, asker: Asker<'_>, params: &DraftSendParams) -> RpcError {
    let id = params.id;
    let found = state
        .store
        .read(move |conn| {
            let Some(draft) = drafts::get(conn, id)? else {
                return Ok(None);
            };
            let files = drafts::attachments(conn, id)?;
            Ok(Some((draft, files)))
        })
        .await;
    let (draft, files) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return RpcError::new(codes::NOT_FOUND, "no such draft"),
        Err(error) => return crate::session::internal(error),
    };
    if draft.sending {
        return RpcError::new(codes::CONFLICT, "this message is already being sent");
    }
    let people: Vec<Person> = draft.to.iter().chain(&draft.cc).chain(&draft.bcc).cloned().collect();
    if people.is_empty() {
        return RpcError::new(codes::INVALID_PARAMS, "the draft has no recipients");
    }
    let subject = if draft.subject.trim().is_empty() {
        "(no subject)".to_owned()
    } else {
        draft.subject.clone()
    };
    let verb = if params.send_at.is_some() { "Schedule" } else { "Send" };
    let about = About {
        account_id: draft.account_id.clone(),
        reason: Reason::Sending,
        description: format!("{verb} “{subject}” to {}{}", names(&people), agent_files(&files)),
        draft: Some((draft.id, draft.updated_at)),
        change: None,
        send: Some(agent_sends::fingerprint(&draft)),
        people,
        subject,
    };
    hold(state, asker, about).await
}

/// ", with report.pdf from an agent": the files an agent added, which are why
/// the send waits (ADR-0023 §9).
fn agent_files(files: &[drafts::Attachment]) -> String {
    let added: Vec<&str> = files
        .iter()
        .filter(|file| file.agent_origin.is_some())
        .map(|file| file.name.as_str())
        .collect();
    match added.as_slice() {
        [] => String::new(),
        [one] => format!(", with {one} from an agent"),
        many => format!(", with {} files from an agent", many.len()),
    }
}

/// "Bob, Ada and 2 others".
fn names(people: &[Person]) -> String {
    let name = |person: &Person| {
        person
            .name
            .clone()
            .filter(|name| !name.trim().is_empty())
            .or_else(|| person.address.clone())
            .unwrap_or_default()
    };
    match people {
        [] => String::new(),
        [one] => name(one),
        [one, two] => format!("{} and {}", name(one), name(two)),
        [one, two, rest @ ..] => format!("{}, {} and {} others", name(one), name(two), rest.len()),
    }
}

/// What a held block would do: whom it is about, and how much mail moves.
pub(crate) fn describe_block(address: &str, count: usize) -> String {
    let messages = if count == 1 {
        "1 message"
    } else {
        &format!("{count} messages")
    };
    format!("Block {} and move {messages} to Junk", address.trim())
}

/// The most messages shown of a block, which can be about a whole inbox.
/// Other requests name fewer than the most one may.
pub(crate) const MAX_SHOWN: usize = 500;

/// The messages an agent's request is about, as they are now, for the person
/// to see; `to`: the folder it would move them to.
pub(crate) async fn change(state: &State, ids: &[i64], to: Option<i64>) -> Result<HeldChange, RpcError> {
    let ids = ids.to_vec();
    state
        .store
        .read(move |conn| {
            let mut found = Vec::new();
            for id in ids {
                found.extend(held_message(conn, id)?);
            }
            let to_folder = match to {
                Some(id) => mailboxes::get(conn, id)?.map(|folder| folder.name),
                None => None,
            };
            Ok(HeldChange {
                messages: found,
                to_folder,
            })
        })
        .await
        .map_err(crate::session::internal)
}

fn held_message(conn: &rusqlite::Connection, id: i64) -> Result<Option<HeldMessage>, StoreError> {
    let Some(message) = messages::get(conn, id)? else {
        return Ok(None);
    };
    let Some(folder) = mailboxes::get(conn, message.mailbox_id)? else {
        return Ok(None);
    };
    Ok(Some(HeldMessage {
        id,
        account_id: folder.account_id,
        folder: folder.name,
        subject: message.subject,
        from: message.from,
        received_at: message.received_at,
        message_id: message.message_id,
    }))
}

/// Whether the messages a held change names are still those the person saw:
/// once a message is gone, its number can be given to another. One that is
/// gone and not replaced is the change's own to refuse.
async fn still_those(state: &State, hold: &Hold) -> Result<(), RpcError> {
    let Some(change) = hold.hold.about.as_deref().map(serde_json::from_str::<HeldChange>) else {
        return Ok(());
    };
    let change =
        change.map_err(|error| crate::session::internal(StoreError::Corrupt(format!("held change: {error}"))))?;
    let same = state
        .store
        .read(move |conn| {
            for seen in change.messages {
                if let Some(now) = held_message(conn, seen.id)?
                    && (&now.account_id, &now.message_id, &now.subject)
                        != (&seen.account_id, &seen.message_id, &seen.subject)
                {
                    return Ok(false);
                }
            }
            Ok(true)
        })
        .await
        .map_err(crate::session::internal)?;
    if same {
        return Ok(());
    }
    Err(RpcError::new(
        codes::CONFLICT,
        "the messages changed after this was asked, so nothing was done; it needs asking again",
    ))
}

/// What a held change to many messages, or deleting them, would do.
pub(crate) fn describe(method: &str, count: usize) -> String {
    let messages = if count == 1 {
        "1 message".to_owned()
    } else {
        format!("{count} messages")
    };
    match method {
        methods::MESSAGE_DELETE => format!("Delete {messages} for good"),
        methods::MESSAGE_ARCHIVE => format!("Archive {messages}"),
        methods::MESSAGE_TRASH => format!("Move {messages} to the Trash"),
        methods::MESSAGE_MOVE => format!("Move {messages} to another folder"),
        methods::MESSAGE_SET_FLAGS => format!("Change the flags of {messages}"),
        methods::MESSAGE_SET_LABELS => format!("Change the labels of {messages}"),
        methods::MESSAGE_PIN => format!("Pin or unpin {messages}"),
        methods::MESSAGE_SET_ASIDE => format!("Set aside or bring back {messages}"),
        methods::MESSAGE_SNOOZE => format!("Snooze {messages}"),
        methods::MESSAGE_REMIND => format!("Set reminders on {messages}"),
        other => format!("{other} on {messages}"),
    }
}

/// Holds, newest first; only those waiting when asked. Only the app gets here.
pub(crate) async fn list(state: &State, params: HoldListParams) -> Result<Value, RpcError> {
    let limit = params.limit.unwrap_or(DEFAULT_PAGE);
    if !(1..=MAX_PAGE).contains(&limit) {
        return Err(RpcError::new(
            codes::INVALID_PARAMS,
            format!("limit must be 1 to {MAX_PAGE}"),
        ));
    }
    let (pending, now) = (params.pending, compose::now_ms());
    let holds = state
        .store
        .read(move |conn| {
            holds::list(conn, pending, now, limit)?
                .into_iter()
                .map(|hold| viewed(conn, hold, now))
                .collect::<Result<Vec<_>, _>>()
        })
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(HoldListResult { holds }))
}

/// One hold: for an agent, if its account is in `scope`.
pub(crate) async fn get(state: &State, params: HoldRef, scope: Option<Vec<String>>) -> Result<Value, RpcError> {
    let (id, now) = (params.id, compose::now_ms());
    // An agent knows which messages it named; some of their accounts may be
    // closed to it since.
    let for_agent = scope.is_some();
    let found = state
        .store
        .read(move |conn| match holds::get(conn, id, now)? {
            Some(hold) => {
                let account = hold.hold.account_id.clone();
                let mut view = viewed(conn, hold, now)?;
                if for_agent {
                    view.about = None;
                }
                Ok(Some((account, view)))
            }
            None => Ok(None),
        })
        .await
        .map_err(crate::session::internal)?
        .filter(|(account, _)| scope.is_none_or(|open| open.contains(account)))
        .ok_or_else(|| RpcError::new(codes::NOT_FOUND, "no such hold"))?;
    Ok(json!(found.1))
}

/// The person approves: it runs, as the agent asked; a suggested voice or
/// signature as the person edited it, if they did.
pub(crate) async fn approve(state: &Arc<State>, params: HoldApproveParams) -> Result<Value, RpcError> {
    let (id, now) = (params.id, compose::now_ms());
    if let Some(edit) = &params.signature {
        let found = state
            .store
            .read(move |conn| holds::get(conn, id, now))
            .await
            .map_err(crate::session::internal)?;
        match found {
            Some(hold) if hold.hold.method == methods::SIGNATURE_SUGGEST => {
                let asked: SignatureSuggestParams = serde_json::from_str(&hold.hold.params)
                    .map_err(|error| RpcError::new(codes::INVALID_PARAMS, error.to_string()))?;
                crate::signatures::check_edit(state, asked, edit.clone()).await?;
            }
            Some(_) => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "only a suggested signature can be changed this way before it is approved",
                ));
            }
            None => return Err(RpcError::new(codes::NOT_FOUND, "no such hold")),
        }
    }
    if let Some(text) = &params.text {
        let found = state
            .store
            .read(move |conn| holds::get(conn, id, now))
            .await
            .map_err(crate::session::internal)?;
        match found {
            Some(hold) if hold.hold.method == methods::VOICE_SUGGEST => crate::voice::check_edit(text)?,
            Some(_) => {
                return Err(RpcError::new(
                    codes::INVALID_PARAMS,
                    "only a suggested voice can be changed before it is approved",
                ));
            }
            None => return Err(RpcError::new(codes::NOT_FOUND, "no such hold")),
        }
    }
    let decided = state
        .store
        .write(move |tx| {
            let hold = holds::decide(tx, id, true, now)?;
            if hold.is_some() {
                audit::decided(tx, id, Decision::Approved)?;
            }
            Ok(hold)
        })
        .await
        .map_err(crate::session::internal)?
        .value;
    let Some(hold) = decided else {
        return Err(not_waiting(state, id).await);
    };
    let outcome = run(state, &hold, params.text, params.signature).await;
    match &outcome {
        // An agent's change, though approved: undoable for a day like its others.
        Ok(result) => {
            actions::keep_undo_for_agent(state, result).await;
        }
        Err(error) => tracing::info!(hold = id, error = %error.message, "an approved request could not run"),
    }
    let outcome = outcome.map(|result| result.to_string()).map_err(|error| error.message);
    state
        .store
        .write(move |tx| holds::finish(tx, id, outcome.as_deref().map_err(String::as_str)))
        .await
        .map_err(crate::session::internal)?;
    get(state, HoldRef { id }, None).await
}

/// The person says no.
pub(crate) async fn reject(state: &State, params: HoldRef) -> Result<Value, RpcError> {
    let (id, now) = (params.id, compose::now_ms());
    let decided = state
        .store
        .write(move |tx| {
            let hold = holds::decide(tx, id, false, now)?;
            if hold.is_some() {
                audit::decided(tx, id, Decision::Rejected)?;
            }
            Ok(hold)
        })
        .await
        .map_err(crate::session::internal)?
        .value;
    if decided.is_none() {
        return Err(not_waiting(state, id).await);
    };
    get(state, HoldRef { id }, None).await
}

async fn not_waiting(state: &State, id: i64) -> RpcError {
    let now = compose::now_ms();
    match state.store.read(move |conn| holds::get(conn, id, now)).await {
        Ok(Some(_)) => RpcError::new(
            codes::CONFLICT,
            "this is not waiting any more: it was decided, or expired",
        ),
        Ok(None) => RpcError::new(codes::NOT_FOUND, "no such hold"),
        Err(error) => crate::session::internal(error),
    }
}

/// Run an approved request as the agent made it; `text` and `signature`, a
/// suggested voice or signature as the person edited it.
async fn run(
    state: &Arc<State>,
    hold: &Hold,
    text: Option<String>,
    signature: Option<SignatureSuggestParams>,
) -> Result<Value, RpcError> {
    let params: Value = serde_json::from_str(&hold.hold.params)
        .map_err(|error| crate::session::internal(StoreError::Corrupt(format!("held request: {error}"))))?;
    fn parse<T: serde::de::DeserializeOwned>(params: Value) -> Result<T, RpcError> {
        serde_json::from_value(params).map_err(|error| RpcError::new(codes::INVALID_PARAMS, error.to_string()))
    }
    // A block is about whoever it names, not the messages shown.
    if hold.hold.method != methods::SENDER_BLOCK {
        still_those(state, hold).await?;
    }
    match hold.hold.method.as_str() {
        methods::DRAFT_SEND => {
            let version = hold.hold.draft.map(|(_, version)| version);
            compose::send_unchanged(state, parse(params)?, version).await
        }
        methods::MESSAGE_DELETE => actions::delete_forever(state, parse(params)?).await,
        methods::MESSAGE_ARCHIVE => actions::archive(state, parse(params)?).await,
        methods::MESSAGE_TRASH => actions::trash(state, parse(params)?).await,
        methods::MESSAGE_MOVE => actions::move_to(state, parse(params)?).await,
        methods::MESSAGE_SET_FLAGS => actions::set_flags(state, parse(params)?).await,
        methods::MESSAGE_SET_LABELS => crate::labels::set(state, parse(params)?).await,
        methods::MESSAGE_PIN => actions::pin(state, parse(params)?).await,
        methods::MESSAGE_SET_ASIDE => actions::set_aside(state, parse(params)?).await,
        methods::MESSAGE_SNOOZE => actions::snooze(state, parse(params)?).await,
        methods::MESSAGE_REMIND => actions::remind(state, parse(params)?).await,
        methods::VOICE_SUGGEST => crate::voice::apply(state, parse(params)?, text).await,
        methods::SIGNATURE_SUGGEST => crate::signatures::apply(state, parse(params)?, signature).await,
        methods::SENDER_BLOCK => actions::block(state, parse(params)?).await,
        methods::NOTE_ADD => {
            let session = Some(hold.hold.session.clone());
            crate::notes::add(state, parse(params)?, regards_store::notes::Author::Agent, session).await
        }
        other => Err(RpcError::new(codes::INTERNAL_ERROR, format!("{other} cannot be held"))),
    }
}

/// A hold as shown, with the earlier request to send the same message if
/// there was one within the last day.
fn viewed(conn: &rusqlite::Connection, hold: Hold, now: i64) -> Result<HoldView, StoreError> {
    let mut repeats = None;
    if hold.hold.reason == Reason::Sending
        && let Some(asked) = agent_sends::of_hold(conn, hold.id)?
    {
        let since = asked.asked_at - agent_sends::REPEAT_WITHIN_MS;
        let earlier = agent_sends::same_before(conn, &hold.hold.account_id, &asked.fingerprint, since, Some(asked.id))?;
        if let Some(earlier) = earlier {
            let status = match earlier.hold_id {
                Some(id) => holds::get(conn, id, now)?.map(|hold| status_view(hold.status)),
                None => None,
            };
            repeats = Some(HoldRepeat {
                asked_at: earlier.asked_at,
                // A hold forgotten since is not named.
                hold_id: earlier.hold_id.filter(|_| status.is_some()),
                status,
            });
        }
    }
    Ok(view(hold, repeats))
}

fn status_view(status: Status) -> HoldStatus {
    match status {
        Status::Pending => HoldStatus::Pending,
        Status::Approved => HoldStatus::Approved,
        Status::Rejected => HoldStatus::Rejected,
        Status::Expired => HoldStatus::Expired,
        Status::Failed => HoldStatus::Failed,
    }
}

fn view(hold: Hold, repeats: Option<HoldRepeat>) -> HoldView {
    let Hold {
        id,
        hold,
        status,
        decided_at,
        result,
        error,
    } = hold;
    HoldView {
        id,
        created_at: hold.created_at,
        expires_at: hold.expires_at,
        session: hold.session,
        client: hold.client,
        account_id: hold.account_id,
        method: hold.method,
        params: serde_json::from_str(&hold.params).unwrap_or(Value::Null),
        description: hold.description,
        reason: match hold.reason {
            Reason::Sending => HoldReason::Sending,
            Reason::Bulk => HoldReason::Bulk,
            Reason::Delete => HoldReason::Delete,
            Reason::Voice => HoldReason::Voice,
            Reason::Note => HoldReason::Note,
            Reason::Signature => HoldReason::Signature,
        },
        draft_id: hold.draft.map(|(id, _)| id),
        status: status_view(status),
        decided_at,
        result: result.and_then(|text| serde_json::from_str(&text).ok()),
        error,
        repeats,
        about: hold.about.as_deref().and_then(|text| serde_json::from_str(text).ok()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: Option<&str>, address: &str) -> Person {
        Person {
            name: name.map(str::to_owned),
            address: Some(address.into()),
        }
    }

    #[test]
    fn people_are_named_briefly() {
        let bob = person(Some("Bob"), "bob@example.test");
        let ada = person(None, "ada@example.test");
        assert_eq!(names(std::slice::from_ref(&bob)), "Bob");
        assert_eq!(names(&[bob.clone(), ada.clone()]), "Bob and ada@example.test");
        assert_eq!(
            names(&[bob.clone(), ada.clone(), bob, ada]),
            "Bob, ada@example.test and 2 others"
        );
        assert_eq!(describe(methods::MESSAGE_DELETE, 1), "Delete 1 message for good");
        assert_eq!(describe(methods::MESSAGE_ARCHIVE, 120), "Archive 120 messages");
    }
}
