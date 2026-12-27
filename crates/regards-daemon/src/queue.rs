//! The operation queue runner (ADR-0010): one task per account sends
//! pending operations to the server, oldest first.
//!
//! - **Connection trouble** (offline, timeouts, TLS): everything still due is
//!   retried later, backing off from 5 s to 10 min.
//! - **A server refusal**, or a mailbox whose UIDVALIDITY changed: the
//!   operation can never apply. It is dropped and the mailbox is synced, which
//!   brings the local copy back to the server's state, and the account's sync
//!   status shows why.

use crate::State;
use crate::sync::{self, SyncError};
use regards_imap::{ImapError, Moved, Session, SystemFlag};
use regards_ipc::protocol::{
    RefusedChange, RpcError, ServerChange, ServerStatusParams, ServerStatusResult, WaitingChange,
};
use regards_store::mailboxes::{self, Mailbox};
use regards_store::operations::{self, FlagName, Operation, OperationKind};
use regards_store::{accounts, labels, messages};
use serde_json::{Value, json};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::Notify;

const FIRST_RETRY: Duration = Duration::from_secs(5);
const MAX_RETRY: Duration = Duration::from_secs(10 * 60);
/// How many refused changes are kept to be asked about.
const MAX_REFUSED: usize = 200;

/// One runner per account with pending work.
#[derive(Default)]
pub(crate) struct Queue {
    runners: Runners,
    /// The changes the server refused since the daemon started, newest first
    /// (`server.status`).
    refused: Mutex<VecDeque<RefusedChange>>,
    /// The daemon's state, for waking from code that holds only a reference to it.
    state: std::sync::OnceLock<std::sync::Weak<State>>,
}

impl Queue {
    /// Remember the daemon's state, once it is shared (at start).
    pub(crate) fn attach(&self, state: &Arc<State>) {
        let _ = self.state.set(Arc::downgrade(state));
    }

    /// [`Queue::wake`], from code without the shared state at hand (a sync).
    pub(crate) fn wake_account(&self, account_id: &str) {
        if let Some(state) = self.state.get().and_then(std::sync::Weak::upgrade) {
            self.wake(&state, account_id);
        }
    }

    /// Make sure a runner is working on `account_id`'s operations now.
    pub(crate) fn wake(&self, state: &Arc<State>, account_id: &str) {
        let Some(notify) = self.runners.tell(account_id) else {
            return;
        };
        let runner = Runner {
            state: Arc::clone(state),
            account_id: account_id.to_owned(),
            notify,
        };
        tokio::spawn(async move {
            loop {
                run(&runner.state, &runner.account_id, &runner.notify).await;
                if runner.state.queue.runners.may_stop(&runner.account_id, &runner.notify) {
                    return;
                }
            }
        });
    }

    /// Start runners for every account with pending operations, for example at startup.
    pub(crate) fn wake_all(state: &Arc<State>) {
        let state = Arc::clone(state);
        tokio::spawn(async move {
            match state.store.read(operations::accounts_with_pending).await {
                Ok(accounts) => {
                    for account in accounts {
                        state.queue.wake(&state, &account);
                    }
                }
                Err(error) => tracing::error!(%error, "cannot read the operation queue"),
            }
        });
    }

    /// The account's server answered again: send what waits for a retry now,
    /// not after its backoff.
    pub(crate) async fn retry_now(state: &Arc<State>, account_id: &str) {
        let id = account_id.to_owned();
        let now = now_ms();
        // Read first: most reconnects find nothing waiting, and a write would notify every client.
        match state.store.read(move |conn| operations::next_due_at(conn, &id)).await {
            Ok(Some(next)) if next > now => {}
            Ok(_) => return,
            Err(error) => return tracing::warn!(%error, "cannot read the operation queue"),
        }
        let id = account_id.to_owned();
        match state
            .store
            .write(move |tx| operations::retry_all_now(tx, &id, now))
            .await
        {
            Ok(_) => state.queue.wake(state, account_id),
            Err(error) => tracing::warn!(%error, "cannot reschedule queued actions"),
        }
    }

    /// Keep a change the server refused, for those who ask what became of it.
    fn note_refused(&self, refused: RefusedChange) {
        let mut kept = self.refused.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.push_front(refused);
        kept.truncate(MAX_REFUSED);
    }

    /// The changes the server refused in `accounts`, newest first.
    fn refused_in(&self, accounts: &[String]) -> Vec<RefusedChange> {
        let kept = self.refused.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        kept.iter()
            .filter(|refused| accounts.contains(&refused.account_id))
            .cloned()
            .collect()
    }
}

/// The accounts with a runner, and how each is told of new work.
#[derive(Default)]
struct Runners(Mutex<HashMap<String, Arc<Notify>>>);

impl Runners {
    /// Tell the account's runner to look again. `Some`: it has none, and the
    /// caller starts one that is told this way.
    fn tell(&self, account_id: &str) -> Option<Arc<Notify>> {
        let mut runners = self.lock();
        if let Some(notify) = runners.get(account_id) {
            notify.notify_one();
            return None;
        }
        let notify = Arc::new(Notify::new());
        runners.insert(account_id.to_owned(), Arc::clone(&notify));
        Some(notify)
    }

    /// The runner found nothing left to do: whether that still holds. It may
    /// have been told of an action since its last look; from here on, the next
    /// one starts a new runner.
    fn may_stop(&self, account_id: &str, notify: &Notify) -> bool {
        let mut runners = self.lock();
        let told = std::pin::pin!(notify.notified()).enable();
        if !told {
            runners.remove(account_id);
        }
        !told
    }

    /// The runner told by `notify` is gone; one started since keeps its place.
    fn gone(&self, account_id: &str, notify: &Arc<Notify>) {
        let mut runners = self.lock();
        if runners.get(account_id).is_some_and(|now| Arc::ptr_eq(now, notify)) {
            runners.remove(account_id);
        }
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Arc<Notify>>> {
        self.0.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// An account's runner. Its place in [`Runners`] is given up when its task
/// ends, however it does: after a panic, the next action starts another.
struct Runner {
    state: Arc<State>,
    account_id: String,
    notify: Arc<Notify>,
}

impl Drop for Runner {
    fn drop(&mut self) {
        self.state.queue.runners.gone(&self.account_id, &self.notify);
    }
}

/// How long to wait before the next look: until `next` is due, but after
/// `failures` in a row at least a while that grows. What failed may be due
/// still, and would be tried again without a pause.
pub(crate) fn pause(next: i64, now: i64, failures: u32) -> Duration {
    let due = Duration::from_millis(u64::try_from(next - now).unwrap_or(0));
    match failures {
        0 => due,
        _ => due.max(FIRST_RETRY.saturating_mul(1 << (failures - 1).min(10)).min(MAX_RETRY)),
    }
}

async fn run(state: &Arc<State>, account_id: &str, notify: &Notify) {
    let mut failures = 0;
    loop {
        match process_due(state, account_id).await {
            Ok(()) => failures = 0,
            Err(error) => {
                failures += 1;
                tracing::warn!(account = %account_id, %error, "operation queue paused");
            }
        }
        let id = account_id.to_owned();
        let next = match state.store.read(move |conn| operations::next_due_at(conn, &id)).await {
            Ok(Some(next)) => next,
            // Nothing left: stop; the next action starts a runner again.
            Ok(None) => return,
            Err(error) => {
                failures += 1;
                tracing::warn!(account = %account_id, %error, "cannot read the operation queue");
                0
            }
        };
        let wait = pause(next, now_ms(), failures);
        tokio::select! {
            () = tokio::time::sleep(wait) => {}
            () = notify.notified() => {}
        }
    }
}

async fn process_due(state: &Arc<State>, account_id: &str) -> Result<(), SyncError> {
    let id = account_id.to_owned();
    let now = now_ms();
    let due = state.store.read(move |conn| operations::due(conn, &id, now)).await?;
    if due.is_empty() {
        return Ok(());
    }
    let mut session = match sync::login(state, account_id).await {
        Ok(session) => session,
        Err(error) => {
            postpone(state, &due, &error.to_string()).await?;
            return Err(error);
        }
    };
    let outcome = send(state, &mut session, account_id, &due).await;
    session.logout().await;
    outcome
}

async fn send(state: &Arc<State>, session: &mut Session, account_id: &str, due: &[Operation]) -> Result<(), SyncError> {
    let mut selected: Option<(i64, u32)> = None;
    let mut mailboxes_cache: HashMap<i64, Option<Mailbox>> = HashMap::new();
    let mut to_sync: Vec<Mailbox> = Vec::new();
    for (index, operation) in due.iter().enumerate() {
        let mailbox = match mailboxes_cache.get(&operation.mailbox_id) {
            Some(mailbox) => mailbox.clone(),
            None => {
                let id = operation.mailbox_id;
                let mailbox = state.store.read(move |conn| mailboxes::get(conn, id)).await?;
                mailboxes_cache.insert(id, mailbox.clone());
                mailbox
            }
        };
        let Some(mailbox) = mailbox else {
            // The mailbox is gone, and with it the operation (cascade); nothing to send.
            continue;
        };
        // No sync of the folder while the change is sent and recorded done
        // (`Tracker::hold_folder`): one that read the flags before it, and
        // saved them after, would undo it locally.
        let _held = state.sync.hold_folder(mailbox.id).await;

        // Re-read it: an undo may have withdrawn or shrunk it since the batch was read.
        let id = operation.id;
        let Some(operation) = state.store.read(move |conn| operations::get(conn, id)).await? else {
            continue;
        };
        let operation = &operation;
        let target = match operation.target_mailbox_id {
            Some(target) => {
                let found = state.store.read(move |conn| mailboxes::get(conn, target)).await?;
                let Some(found) = found else {
                    continue; // The target is gone, and the operation with it (cascade).
                };
                Some(found)
            }
            None => None,
        };

        let result = async {
            let uid_validity = match selected {
                Some((id, validity)) if id == mailbox.id => validity,
                _ => {
                    let validity = session.select(&mailbox.remote_name).await?.uid_validity;
                    selected = Some((mailbox.id, validity));
                    validity
                }
            };
            if uid_validity != operation.uid_validity {
                return Ok(Sent::Void);
            }
            let uids = crate::backfill::uid_set(&operation.uids);
            match (&operation.kind, &target) {
                (OperationKind::Move, Some(target)) => {
                    let moved = session.move_messages(&uids, &target.remote_name).await?;
                    Ok(Sent::Moved(moved))
                }
                (OperationKind::Move | OperationKind::Copy, None) => Ok(Sent::Void),
                (OperationKind::Copy, Some(target)) => {
                    // A Gmail label added; the copy comes back in the label folder's next sync.
                    session.copy_messages(&uids, &target.remote_name).await?;
                    Ok(Sent::Done)
                }
                (OperationKind::Delete, _) => {
                    session.delete_messages(&uids).await?;
                    Ok(Sent::Deleted)
                }
                (kind, _) => {
                    let flags: Vec<SystemFlag> = operation.flags.iter().map(|flag| system_flag(*flag)).collect();
                    session
                        .store_flags(&uids, *kind == OperationKind::AddFlags, &flags)
                        .await?;
                    Ok::<_, ImapError>(Sent::Done)
                }
            }
        }
        .await;

        match result {
            Ok(Sent::Done) => finish(state, operation.id).await?,
            Ok(Sent::Deleted) => {
                let (id, mailbox_id, uids) = (operation.id, operation.mailbox_id, operation.uids.clone());
                state
                    .store
                    .write(move |tx| {
                        messages::delete_uids(tx, mailbox_id, &uids)?;
                        operations::remove(tx, id)
                    })
                    .await?;
            }
            Ok(Sent::Moved(moved)) => {
                let target = target.expect("moves have a target");
                if complete_move(state, operation, &target, moved).await? && !to_sync.iter().any(|m| m.id == target.id)
                {
                    to_sync.push(target);
                }
            }
            Ok(Sent::Void) => {
                tracing::warn!(account = %account_id, "dropping an action for a mailbox that was rebuilt on the server");
                give_up(
                    state,
                    account_id,
                    operation,
                    &mailbox,
                    "the folder changed on the server",
                )
                .await?;
            }
            Err(error) if is_transient(&error) => {
                postpone(state, &due[index..], &error.to_string()).await?;
                return Err(error.into());
            }
            Err(error) => {
                tracing::warn!(account = %account_id, %error, "the server refused an action");
                give_up(state, account_id, operation, &mailbox, &error.to_string()).await?;
            }
        }
    }
    // Moved without new UIDs: each target's sync finds them by Message-ID now
    // rather than at its next turn, which on some servers never comes (#353).
    for target in to_sync {
        if let Err(error) = sync::sync_mailbox(state, session, &target).await {
            tracing::warn!(account = %account_id, %error, "could not sync a folder messages were moved to");
        }
    }
    Ok(())
}

/// What sending one operation achieved.
enum Sent {
    Done,
    /// Gone from the server for good.
    Deleted,
    /// Moved; where to, when the server said (COPYUID).
    Moved(Option<Moved>),
    /// Can never apply (the mailbox was rebuilt, or the target is gone).
    Void,
}

async fn finish(state: &State, id: i64) -> Result<(), SyncError> {
    state.store.write(move |tx| operations::remove(tx, id)).await?;
    Ok(())
}

/// The server moved the messages: put the local rows where they now are.
/// Whether it did not say their new UIDs, so that some may wait for the
/// target's sync.
async fn complete_move(
    state: &State,
    operation: &Operation,
    target: &Mailbox,
    moved: Option<Moved>,
) -> Result<bool, SyncError> {
    // New UIDs are only meaningful under the target UIDVALIDITY we know (or
    // will learn on its first sync).
    let pairs = moved
        .filter(|moved| target.uid_validity.is_none_or(|v| v == i64::from(moved.uid_validity)))
        .map(|moved| moved.uids);
    let unknown = pairs.is_none();
    let (id, source, target, uids) = (operation.id, operation.mailbox_id, target.id, operation.uids.clone());
    state
        .store
        .write(move |tx| {
            messages::complete_move(tx, source, target, &uids, pairs.as_deref())?;
            operations::remove(tx, id)
        })
        .await?;
    Ok(unknown)
}

/// Drop an operation that can never apply, and resync its mailbox so the
/// local copy shows the server's state again.
async fn give_up(
    state: &Arc<State>,
    account_id: &str,
    operation: &Operation,
    mailbox: &Mailbox,
    reason: &str,
) -> Result<(), SyncError> {
    let (id, source, uids, kind, target) = (
        operation.id,
        operation.mailbox_id,
        operation.uids.clone(),
        operation.kind,
        operation.target_mailbox_id,
    );
    let account = account_id.to_owned();
    let committed = state
        .store
        .write(move |tx| {
            // The messages it was about, before a sync renumbers anything.
            let message_ids: Vec<i64> = messages::by_uids(tx, source, &uids)?
                .into_iter()
                .map(|message| message.id)
                .collect();
            operations::remove(tx, id)?;
            if kind == OperationKind::Move {
                // Show the messages where they still are on the server.
                messages::set_moving_to(tx, source, &uids, None)?;
            }
            if let (OperationKind::Copy, Some(target)) = (kind, target) {
                // The labels it was adding are not there after all.
                for uid in &uids {
                    if let Some(message_id) = messages::message_id_of(tx, source, *uid)? {
                        labels::remove_pending(tx, &account, &message_id, target)?;
                    }
                }
            }
            Ok(message_ids)
        })
        .await?;
    state.queue.note_refused(RefusedChange {
        account_id: account_id.to_owned(),
        change: change_of(kind),
        message_ids: committed.value,
        reason: reason.to_owned(),
        refused_at: now_ms(),
    });
    state.sync.note_error(
        account_id,
        &format!("A change could not be made on the server: {reason}"),
    );
    let (state, account_id, mailbox) = (Arc::clone(state), account_id.to_owned(), mailbox.clone());
    tokio::spawn(async move {
        if let Ok(mut session) = sync::login(&state, &account_id).await {
            let _ = sync::sync_mailbox(&state, &mut session, &mailbox).await;
            session.logout().await;
        }
    });
    Ok(())
}

/// How a queued operation reads to those who ask about it.
fn change_of(kind: OperationKind) -> ServerChange {
    match kind {
        OperationKind::Move => ServerChange::Move,
        OperationKind::Copy => ServerChange::Label,
        OperationKind::Delete => ServerChange::Delete,
        OperationKind::AddFlags | OperationKind::RemoveFlags => ServerChange::Flags,
    }
}

/// `server.status`: the changes the server has not been told yet, and those
/// it refused, in `scope` (`None`: the account asked for, or all of them).
pub(crate) async fn status(
    state: &State,
    params: ServerStatusParams,
    scope: Option<Vec<String>>,
) -> Result<Value, RpcError> {
    let asked = params.account_id;
    let (accounts, waiting) = state
        .store
        .read(move |conn| {
            let accounts: Vec<String> = match (scope, asked) {
                (Some(scope), _) => scope,
                (None, Some(account)) => vec![account],
                (None, None) => accounts::agent_access(conn)?.into_iter().map(|(id, _)| id).collect(),
            };
            let mut waiting = Vec::new();
            for account in &accounts {
                for operation in operations::waiting(conn, account)? {
                    waiting.push(WaitingChange {
                        account_id: account.clone(),
                        change: change_of(operation.kind),
                        message_ids: messages::by_uids(conn, operation.mailbox_id, &operation.uids)?
                            .into_iter()
                            .map(|message| message.id)
                            .collect(),
                        attempts: operation.attempts,
                        error: operation.last_error,
                        retry_at: operation.next_attempt_at,
                    });
                }
            }
            Ok((accounts, waiting))
        })
        .await
        .map_err(crate::session::internal)?;
    Ok(json!(ServerStatusResult {
        waiting,
        refused: state.queue.refused_in(&accounts),
    }))
}

async fn postpone(state: &State, operations: &[Operation], error: &str) -> Result<(), SyncError> {
    let now = now_ms();
    let updates: Vec<(i64, i64)> = operations
        .iter()
        .map(|operation| {
            let delay = FIRST_RETRY
                .saturating_mul(2u32.saturating_pow(operation.attempts.min(16)))
                .min(MAX_RETRY);
            (operation.id, now + delay.as_millis() as i64)
        })
        .collect();
    let error = error.to_owned();
    state
        .store
        .write(move |tx| {
            for (id, next) in &updates {
                operations::retry_later(tx, *id, &error, *next)?;
            }
            Ok(())
        })
        .await?;
    Ok(())
}

/// Problems that may go away by themselves.
fn is_transient(error: &ImapError) -> bool {
    matches!(
        error,
        ImapError::Connect(_) | ImapError::Timeout(_) | ImapError::Tls(_) | ImapError::NotImap(_) | ImapError::Closed
    )
}

fn system_flag(flag: FlagName) -> SystemFlag {
    match flag {
        FlagName::Seen => SystemFlag::Seen,
        FlagName::Flagged => SystemFlag::Flagged,
        FlagName::Answered => SystemFlag::Answered,
        FlagName::Draft => SystemFlag::Draft,
        FlagName::Deleted => SystemFlag::Deleted,
    }
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_action_that_comes_in_as_the_runner_stops_is_not_forgotten() {
        let runners = Runners::default();
        let notify = runners.tell("a").expect("the first action starts a runner");
        // It looked, found nothing, and is told of another before it stops.
        assert!(runners.tell("a").is_none());
        assert!(!runners.may_stop("a", &notify), "it looks once more");
        assert!(runners.may_stop("a", &notify));
        // Stopped: the next action starts another, whose place the first
        // one's end does not take.
        let second = runners.tell("a").expect("a new runner");
        runners.gone("a", &notify);
        assert!(runners.tell("a").is_none());
        runners.gone("a", &second);
        assert!(runners.tell("a").is_some());
    }

    #[test]
    fn what_keeps_failing_is_tried_less_and_less_often() {
        let secs = Duration::from_secs;
        assert_eq!(pause(5_000, 2_000, 0), secs(3));
        assert_eq!(pause(0, 2_000, 0), secs(0), "due: now");
        assert_eq!(pause(0, 2_000, 1), FIRST_RETRY);
        assert_eq!(pause(0, 2_000, 3), FIRST_RETRY * 4);
        assert_eq!(pause(0, 2_000, 1_000), MAX_RETRY);
        assert_eq!(pause(900_000, 0, 1), secs(900), "not before it is due");
    }
}
