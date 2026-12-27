//! Drafts in the server's Drafts folder too (plan §5.9), so other devices and
//! webmail have them; drafts written elsewhere can be picked up here.
//!
//! One task, every pass (10 s):
//!
//! 1. **Settles** what the folder's sync found: a copy gone from the server
//!    takes an unchanged draft with it (sent or thrown away elsewhere), and
//!    stray copies are queued for deletion ([`regards_store::draft_sync`]).
//! 2. **Deletes** the queued copies: of drafts sent or discarded here, and
//!    copies replaced by newer ones.
//! 3. **Uploads** drafts left alone a moment (5 s): the new copy
//!    (with its Bcc, `\Draft` and `\Seen`), then the old one is queued.
//!
//! Each account on its own: one whose server cannot be reached waits longer
//! each time (up to 10 min) and holds up no other, and a draft the server
//! refused is not sent again until it changes, or an hour has passed.
//!
//! Only servers with UIDPLUS: without the new copy's UID, replacing it
//! safely is not possible, so drafts then stay on this device.

use crate::State;
use crate::compose::{self, KeptFile};
use crate::sync::{self, SyncError};
use regards_core::headers;
use regards_core::mailbox::Role;
use regards_imap::{ImapError, Session, SystemFlag};
use regards_ipc::protocol::{DraftListParams, MessageListResult, MessageRef, RpcError, codes};
use regards_store::draft_sync::{self, CopyToDelete, Due};
use regards_store::drafts::{self, Content};
use regards_store::{StoreError, accounts, mailboxes, messages};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

/// Drafts uploaded per account and pass.
const BATCH: u32 = 20;
/// How long an account waits after a failure: this, doubling up to the most.
const FIRST_WAIT: Duration = Duration::from_secs(20);
const MAX_WAIT: Duration = Duration::from_secs(10 * 60);
/// How long a draft the server refused is left alone, unless it changes.
const REFUSED_WAIT: Duration = Duration::from_secs(60 * 60);

/// What is not tried for now.
#[derive(Default)]
struct Waiting {
    /// By account: failures in a row, and when to try again.
    accounts: HashMap<String, (u32, Instant)>,
    /// By draft: the version the server refused, and when to try it again.
    drafts: HashMap<i64, (i64, Instant)>,
}

impl Waiting {
    fn account(&self, id: &str, now: Instant) -> bool {
        self.accounts.get(id).is_some_and(|(_, until)| now < *until)
    }

    fn draft(&self, id: i64, version: i64, now: Instant) -> bool {
        self.drafts
            .get(&id)
            .is_some_and(|(refused, until)| *refused == version && now < *until)
    }

    /// The account failed again: the wait it has now.
    fn failed(&mut self, id: &str, now: Instant) -> Duration {
        let failures = self.accounts.get(id).map_or(0, |(failures, _)| *failures);
        let wait = FIRST_WAIT.saturating_mul(1 << failures.min(10)).min(MAX_WAIT);
        self.accounts.insert(id.to_owned(), (failures + 1, now + wait));
        wait
    }
}

pub(crate) async fn run(state: Arc<State>) {
    let mut waiting = Waiting::default();
    loop {
        if let Err(error) = pass(&state, &mut waiting).await {
            tracing::debug!(%error, "drafts not synced with the server for now");
        }
        tokio::time::sleep(state.draft_pace.0).await;
    }
}

/// What one account has to do.
#[derive(Default)]
struct Work {
    delete: Vec<CopyToDelete>,
    upload: Vec<Due>,
}

async fn pass(state: &State, waiting: &mut Waiting) -> Result<(), SyncError> {
    // Read first: an idle pass writes nothing, so it wakes no client.
    if state.store.read(draft_sync::unsettled).await? {
        let gone = state.store.write(draft_sync::settle).await?.value;
        if gone > 0 {
            tracing::info!(gone, "drafts sent or discarded elsewhere");
        }
    }
    let (now, quiet) = (compose::now_ms(), state.draft_pace.1.as_millis() as i64);
    let (copies, due) = state
        .store
        .read(move |conn| {
            Ok((
                draft_sync::copies_to_delete(conn)?,
                draft_sync::due(conn, now, quiet, BATCH)?,
            ))
        })
        .await?;
    let mut accounts: BTreeMap<String, Work> = BTreeMap::new();
    for copy in copies {
        accounts.entry(copy.account_id.clone()).or_default().delete.push(copy);
    }
    let now = Instant::now();
    for draft in due {
        if !waiting.draft(draft.draft_id, draft.version, now) {
            accounts.entry(draft.account_id.clone()).or_default().upload.push(draft);
        }
    }
    for (account_id, work) in accounts {
        if waiting.account(&account_id, now) {
            continue;
        }
        let done = async {
            delete_copies(state, &account_id, work.delete).await?;
            upload(state, &account_id, work.upload, waiting).await
        }
        .await;
        match done {
            Ok(()) => {
                waiting.accounts.remove(&account_id);
            }
            Err(error) => {
                let retry_in = waiting.failed(&account_id, Instant::now());
                tracing::debug!(account = %account_id, %error, ?retry_in, "drafts not synced with the server for now");
            }
        }
    }
    Ok(())
}

async fn delete_copies(state: &State, account_id: &str, copies: Vec<CopyToDelete>) -> Result<(), SyncError> {
    if copies.is_empty() {
        return Ok(());
    }
    let id = account_id.to_owned();
    let exists = state
        .store
        .read(move |conn| Ok(accounts::get(conn, &id)?.is_some()))
        .await?;
    let mut done: Vec<i64> = Vec::new();
    if exists {
        let mut session = sync::login(state, account_id).await?;
        let mut by_folder: BTreeMap<i64, Vec<&CopyToDelete>> = BTreeMap::new();
        for copy in &copies {
            by_folder.entry(copy.mailbox_id).or_default().push(copy);
        }
        for (mailbox_id, folder_copies) in by_folder {
            let found = state.store.read(move |conn| mailboxes::get(conn, mailbox_id)).await?;
            if let Some(folder) = found {
                let mut uids: Vec<u32> = folder_copies.iter().map(|copy| copy.uid).collect();
                uids.sort_unstable();
                let deleted = match session.select(&folder.remote_name).await {
                    Ok(_) => session.delete_messages(&crate::backfill::uid_set(&uids)).await,
                    Err(error) => Err(error),
                };
                match deleted {
                    Ok(()) => {}
                    // Refused (or no UIDPLUS): asking again would not help.
                    Err(ImapError::Refused(reason) | ImapError::Protocol(reason)) => {
                        tracing::warn!(mailbox = mailbox_id, %reason, "old draft copies left on the server");
                    }
                    Err(error) => return Err(error.into()),
                }
            }
            done.extend(folder_copies.iter().map(|copy| copy.id));
        }
        session.logout().await;
    } else {
        done.extend(copies.iter().map(|copy| copy.id));
    }
    state
        .store
        .write(move |tx| draft_sync::copies_deleted(tx, &done))
        .await?;
    Ok(())
}

async fn upload(state: &State, account_id: &str, drafts: Vec<Due>, waiting: &mut Waiting) -> Result<(), SyncError> {
    if drafts.is_empty() {
        return Ok(());
    }
    let id = account_id.to_owned();
    let folder = state
        .store
        .read(move |conn| {
            Ok(mailboxes::list(conn, &id)?
                .into_iter()
                .find(|m| m.role == Some(Role::Drafts)))
        })
        .await?;
    let Some(folder) = folder else { return Ok(()) };
    let mut session: Option<Session> = None;
    for Due {
        draft_id, version: due, ..
    } in drafts
    {
        let copy = match compose::draft_copy(state, draft_id).await {
            Ok(Some(copy)) => copy,
            Ok(None) => continue,
            Err(error) => {
                tracing::warn!(draft = draft_id, error = %error.message, "draft not uploaded");
                continue;
            }
        };
        if session.is_none() {
            let opened = sync::login(state, account_id).await?;
            if !opened.has_capability("UIDPLUS") {
                tracing::debug!(account = %account_id, "drafts stay on this device: the server lacks UIDPLUS");
                opened.logout().await;
                break;
            }
            session = Some(opened);
        }
        let connection = session.as_mut().expect("signed in above");
        let (account, version, mime) = copy;
        let appended = connection
            .append(&folder.remote_name, &[SystemFlag::Draft, SystemFlag::Seen], &mime)
            .await;
        let uid = match appended {
            Ok(Some(uid)) => uid,
            Ok(None) => continue,
            // Too large, or no room: the others may still fit.
            Err(ImapError::Refused(reason)) => {
                tracing::warn!(draft = draft_id, %reason, "the server refused a draft");
                waiting.drafts.insert(draft_id, (due, Instant::now() + REFUSED_WAIT));
                continue;
            }
            Err(error) => return Err(error.into()),
        };
        let mailbox_id = folder.id;
        state
            .store
            .write(move |tx| draft_sync::uploaded(tx, &account, draft_id, version, mailbox_id, uid))
            .await?;
    }
    if let Some(session) = session {
        session.logout().await;
    }
    Ok(())
}

/// Drafts in the server's Drafts folders that were not written here.
pub(crate) async fn elsewhere(state: &State, params: DraftListParams) -> Result<Value, RpcError> {
    let account_id = params.account_id;
    let rows = state
        .store
        .read(move |conn| messages::drafts_elsewhere(conn, account_id.as_deref()))
        .await
        .map_err(crate::session::internal)?;
    let messages = rows.into_iter().map(crate::mail::plain_summary).collect();
    Ok(json!(MessageListResult { messages, next: None }))
}

/// Pick up a draft written elsewhere: a draft here, whose copy it is.
pub(crate) async fn adopt(state: &State, params: MessageRef) -> Result<Value, RpcError> {
    let (message, source) = crate::mail::load(state, params.id).await?;
    let mailbox_id = message.mailbox_id;
    let folder = state
        .store
        .read(move |conn| mailboxes::get(conn, mailbox_id))
        .await
        .map_err(crate::session::internal)?
        .filter(|folder| folder.role == Some(Role::Drafts))
        .ok_or_else(|| RpcError::new(codes::INVALID_PARAMS, "that is not a draft"))?;
    let original = headers::parse(&source);
    let (text, files) = compose::text_and_files(state, source).await?;
    let (uid, message_id, now) = (
        message.uid,
        original.message_id.clone().unwrap_or_default(),
        compose::now_ms(),
    );
    let from = original.from.as_ref().and_then(|person| person.address.clone());
    let id = state
        .store
        .write(move |tx| {
            let account =
                accounts::get(tx, &folder.account_id)?.ok_or_else(|| StoreError::Conflict("no such account".into()))?;
            let identity = match &from {
                Some(address) => regards_store::identities::for_addresses(tx, &account.id, &[address.as_str()])?,
                None => None,
            };
            let content = Content {
                to: original.to,
                cc: original.cc,
                bcc: original.bcc,
                subject: original.subject,
                body: text,
                in_reply_to: original.in_reply_to.first().cloned(),
                references: original.references,
                replying_to: None,
                identity_id: identity.map(|identity| identity.id),
                html: None,
                offer_identity_id: None,
                parts: None,
            };
            let id = draft_sync::adopt(tx, &account.id, &content, (folder.id, uid, &message_id), now)?;
            attach(tx, id, &files)?;
            Ok(id)
        })
        .await
        .map_err(|error| match error {
            StoreError::Conflict(message) => RpcError::new(codes::CONFLICT, message),
            other => crate::session::internal(other),
        })?
        .value;
    compose::view(state, id, true).await
}

fn attach(tx: &rusqlite::Transaction<'_>, draft: i64, files: &[KeptFile]) -> Result<(), StoreError> {
    for (hash, name, mime, size) in files {
        drafts::attach(tx, draft, hash, name, mime, *size)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_account_that_fails_waits_longer_each_time_and_alone() {
        let (mut waiting, now) = (Waiting::default(), Instant::now());
        assert!(!waiting.account("a", now));
        assert_eq!(waiting.failed("a", now), FIRST_WAIT);
        assert!(waiting.account("a", now) && !waiting.account("b", now));
        assert!(!waiting.account("a", now + FIRST_WAIT));
        assert_eq!(waiting.failed("a", now), FIRST_WAIT * 2);
        for _ in 0..100 {
            waiting.failed("a", now);
        }
        assert_eq!(waiting.failed("a", now), MAX_WAIT);
    }

    #[test]
    fn a_draft_the_server_refused_is_tried_again_once_it_changed() {
        let (mut waiting, now) = (Waiting::default(), Instant::now());
        waiting.drafts.insert(7, (3, now + REFUSED_WAIT));
        assert!(waiting.draft(7, 3, now));
        assert!(!waiting.draft(7, 4, now), "changed since");
        assert!(!waiting.draft(8, 3, now));
        assert!(!waiting.draft(7, 3, now + REFUSED_WAIT));
    }
}
