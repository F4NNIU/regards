//! Mail sync with each account's server (ADR-0009):
//!
//! 1. Sign in with the stored password.
//! 2. `LIST`, assign roles, reconcile the mailboxes.
//! 3. For every selectable mailbox, inbox first: new messages' headers, flag
//!    changes of known messages, and deletions.
//!
//! Engine rules from spike 07 §7: deletions are inferred only from a
//! completed `UID SEARCH`; unreadable responses are skipped and counted; a
//! missing HIGHESTMODSEQ is tolerated.

use crate::State;
use crate::feed::Feed;
use regards_core::headers;
use regards_core::mailbox::{Candidate, Role, assign_roles};
use regards_imap::{Auth, FlagUpdate, Flags, ImapError, ImapServer, MessageSet, Selected, Session, Since};
use regards_ipc::protocol::SyncState;
use regards_store::StoreError;
use regards_store::accounts;
use regards_store::mailboxes::{self, Mailbox, Reconciled, RemoteMailbox, SyncPoint};
use regards_store::messages::{self, FlagChange, MessageFlags, NewMessage};
use regards_store::operations;
use regards_vault::SecretKey;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// Why a sync did not complete, in words for the account owner.
#[derive(Debug, thiserror::Error)]
pub(crate) enum SyncError {
    #[error("the account no longer exists")]
    NoAccount,
    #[error("the saved password is missing; remove the account and add it again")]
    NoPassword,
    #[error("the system credential store is not available: {0}")]
    Vault(String),
    #[error(transparent)]
    Token(#[from] crate::oauth::TokenError),
    #[error(transparent)]
    Imap(#[from] ImapError),
    #[error("could not save the result: {0}")]
    Store(#[from] StoreError),
}

/// What one sync of an account changed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Summary {
    pub mailboxes: Reconciled,
    pub messages_added: usize,
    pub flag_changes: usize,
    pub messages_removed: usize,
    /// Server responses that could not be read and were skipped.
    pub unreadable: usize,
}

/// Sync progress per account, for the UI. Every change is announced on the feed.
pub(crate) struct Tracker {
    states: Mutex<HashMap<String, SyncState>>,
    feed: Arc<Feed>,
}

impl Tracker {
    pub(crate) fn new(feed: Arc<Feed>) -> Self {
        Self {
            states: Mutex::default(),
            feed,
        }
    }

    pub(crate) fn get(&self, account_id: &str) -> SyncState {
        self.lock().get(account_id).cloned().unwrap_or_default()
    }

    pub(crate) fn forget(&self, account_id: &str) {
        self.lock().remove(account_id);
        self.feed.bump();
    }

    /// Show a problem in the account's status until the next successful sync.
    pub(crate) fn note_error(&self, account_id: &str, message: &str) {
        self.lock().entry(account_id.to_owned()).or_default().last_error = Some(message.to_owned());
        self.feed.bump();
    }

    /// Record whether a push connection is waiting for new mail; once it is,
    /// a failure noted before is over.
    pub(crate) fn set_push(&self, account_id: &str, active: bool) {
        let mut states = self.lock();
        let state = states.entry(account_id.to_owned()).or_default();
        state.push_active = active;
        if active {
            state.push_error = None;
        }
        drop(states);
        self.feed.bump();
    }

    /// The push connection keeps failing: say why until it works again.
    pub(crate) fn note_push_error(&self, account_id: &str, message: &str) {
        let mut states = self.lock();
        let state = states.entry(account_id.to_owned()).or_default();
        if state.push_error.as_deref() == Some(message) {
            return;
        }
        state.push_error = Some(message.to_owned());
        drop(states);
        self.feed.bump();
    }

    /// Mark a sync as started; `false` if one is already running.
    fn start(&self, account_id: &str) -> bool {
        let started = {
            let mut states = self.lock();
            let state = states.entry(account_id.to_owned()).or_default();
            !std::mem::replace(&mut state.running, true)
        };
        self.feed.bump();
        started
    }

    /// Hold off syncing an account, while its mail is dropped; `false` if
    /// a sync of it is running.
    pub(crate) fn claim(&self, account_id: &str) -> bool {
        self.start(account_id)
    }

    /// Let it sync again, after [`Tracker::claim`].
    pub(crate) fn release(&self, account_id: &str) {
        if let Some(state) = self.lock().get_mut(account_id) {
            state.running = false;
        }
        self.feed.bump();
    }

    fn finish(&self, account_id: &str, outcome: &Result<Summary, SyncError>) {
        let mut states = self.lock();
        let state = states.entry(account_id.to_owned()).or_default();
        state.running = false;
        match outcome {
            Ok(_) => {
                state.last_success_at = Some(now_ms());
                state.last_error = None;
            }
            Err(error) => state.last_error = Some(error.to_string()),
        }
        drop(states);
        self.feed.bump();
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, SyncState>> {
        self.states.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }
}

/// Sync one account. Returns `None` if a sync of it is already running.
pub(crate) async fn sync_account(state: &State, account_id: &str) -> Option<Result<Summary, SyncError>> {
    if !state.sync.start(account_id) {
        return None;
    }
    let outcome = run(state, account_id).await;
    match &outcome {
        Ok(summary) => tracing::info!(account = %account_id, ?summary, "account synced"),
        Err(error) => tracing::warn!(account = %account_id, %error, "account sync failed"),
    }
    state.sync.finish(account_id, &outcome);
    if outcome.is_ok() {
        // The server answered: messages waiting out a retry go now.
        crate::sender::Outbox::retry_now(state, account_id).await;
    }
    Some(outcome)
}

/// Sync every account in the background, for example at startup.
pub(crate) fn spawn_all(state: Arc<State>) {
    tokio::spawn(async move {
        let accounts = match state.store.read(accounts::list).await {
            Ok(accounts) => accounts,
            Err(error) => return tracing::error!(%error, "cannot list accounts to sync"),
        };
        for account in accounts {
            spawn_one(Arc::clone(&state), account.id);
        }
    });
}

/// Sync an account in the background; once a sync succeeds, keep a push
/// connection open for it.
pub(crate) fn spawn_one(state: Arc<State>, account_id: String) {
    tokio::spawn(async move {
        if let Some(Ok(_)) = sync_account(&state, &account_id).await {
            state.watchers.start(&state, &account_id);
            state.backfills.start(&state, &account_id);
        }
    });
}

/// Sign in to an account's IMAP server with its stored password, or with
/// an OAuth access token (renewed once if the server turns a kept one down).
pub(crate) async fn login(state: &State, account_id: &str) -> Result<Session, SyncError> {
    let id = account_id.to_owned();
    let account = state
        .store
        .read(move |conn| accounts::get(conn, &id))
        .await?
        .ok_or(SyncError::NoAccount)?;
    let server = ImapServer {
        host: account.imap.host.clone(),
        port: account.imap.port,
    };
    if crate::oauth::provider_of(account.auth_kind).is_some() {
        let (token, kept) = crate::oauth::access_token(state, &account, None).await?;
        return match Session::sign_in(&server, &account.username, Auth::Bearer(&token), &state.tls).await {
            Err(ImapError::AuthFailed(_)) if kept => {
                let (token, _) = crate::oauth::access_token(state, &account, Some(&token)).await?;
                Ok(Session::sign_in(&server, &account.username, Auth::Bearer(&token), &state.tls).await?)
            }
            other => Ok(other?),
        };
    }
    let vault = crate::accounts::vault(state)
        .await
        .map_err(|error| SyncError::Vault(error.message))?;
    let password = vault
        .get(&SecretKey::from_stored(account.secret_key.clone()))
        .await
        .map_err(|error| SyncError::Vault(error.to_string()))?
        .ok_or(SyncError::NoPassword)?;
    Ok(Session::login(&server, &account.username, &password, &state.tls).await?)
}

async fn run(state: &State, account_id: &str) -> Result<Summary, SyncError> {
    let mut session = login(state, account_id).await?;
    let outcome = sync_with(state, &mut session, account_id).await;
    session.logout().await;
    outcome
}

async fn sync_with(state: &State, session: &mut Session, account_id: &str) -> Result<Summary, SyncError> {
    sync_other_folders(state, session, account_id, None).await
}

/// The folder list and every folder but `except` (the inbox push waits on; `None`: all),
/// on the push connection, so mail that lands elsewhere shows without a
/// restart: Sent from another device, folders filled by server rules, flags
/// changed in webmail. The caller selects its folder again afterwards.
pub(crate) async fn sync_other_folders(
    state: &State,
    session: &mut Session,
    account_id: &str,
    except: Option<i64>,
) -> Result<Summary, SyncError> {
    let mut summary = Summary {
        mailboxes: sync_mailbox_list(state, session, account_id).await?,
        ..Summary::default()
    };
    let id = account_id.to_owned();
    let mailboxes = state.store.read(move |conn| mailboxes::list(conn, &id)).await?;
    for mailbox in mailboxes.into_iter().filter(|m| m.selectable && Some(m.id) != except) {
        let changes = sync_mailbox(state, session, &mailbox).await?;
        summary.messages_added += changes.messages_added;
        summary.flag_changes += changes.flag_changes;
        summary.messages_removed += changes.messages_removed;
        summary.unreadable += changes.unreadable;
    }
    Ok(summary)
}

pub(crate) async fn sync_mailbox_list(
    state: &State,
    session: &mut Session,
    account_id: &str,
) -> Result<Reconciled, SyncError> {
    let listed = session.list_mailboxes().await?;
    let candidates: Vec<Candidate<'_>> = listed
        .iter()
        .map(|m| Candidate {
            name: &m.name,
            delimiter: m.delimiter,
            attributes: &m.attributes,
        })
        .collect();
    let roles = assign_roles(&candidates);
    let remote: Vec<RemoteMailbox> = listed
        .iter()
        .zip(&candidates)
        .zip(roles)
        .map(|((m, candidate), role)| RemoteMailbox {
            remote_name: m.remote_name.clone(),
            name: m.name.clone(),
            delimiter: m.delimiter,
            role,
            selectable: candidate.is_selectable(),
            attributes: m.attributes.clone(),
        })
        .collect();
    let id = account_id.to_owned();
    Ok(state
        .store
        .write(move |tx| mailboxes::reconcile(tx, &id, &remote))
        .await?
        .value)
}

/// What is stored about a mailbox before syncing it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Stored {
    pub uid_validity: Option<u32>,
    pub uid_next: Option<u32>,
    pub highest_modseq: Option<u64>,
    /// Lowest and highest stored UID.
    pub known: Option<(u32, u32)>,
}

/// How to bring a mailbox up to date.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Plan {
    /// UIDVALIDITY changed: every stored UID is meaningless, start over.
    pub reset: bool,
    /// Headers to fetch.
    pub new: Option<MessageSet>,
    /// Keep only fetched messages with at least this UID (`n:*` returns the
    /// last message even when there is none newer).
    pub new_from: u32,
    pub flags: Option<FlagCheck>,
    pub check_deletions: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum FlagCheck {
    /// CONDSTORE: only messages changed after this modseq.
    ChangedSince(u64),
    /// Re-read the flags of the stored UID range.
    Range(u32, u32),
}

/// `window`: how many of the newest messages a first sync fetches.
pub(crate) fn plan(stored: &Stored, selected: &Selected, condstore: bool, window: u32) -> Plan {
    let reset = stored.uid_validity.is_some_and(|v| v != selected.uid_validity);
    let first = reset || stored.uid_validity.is_none() || stored.uid_next.is_none();
    let known = if reset { None } else { stored.known };

    let (new, new_from) = if selected.exists == 0 {
        (None, 1)
    } else if first {
        let start = selected.exists.saturating_sub(window) + 1;
        (Some(MessageSet::Sequence(format!("{start}:*"))), 1)
    } else {
        let next = stored.uid_next.unwrap_or(1);
        let nothing_new = selected.uid_next.is_some_and(|server_next| server_next <= next);
        if nothing_new {
            (None, next)
        } else {
            (Some(MessageSet::Uids(format!("{next}:*"))), next)
        }
    };

    let flags = match (first, known) {
        (true, _) | (_, None) => None,
        (false, Some((low, high))) => match (condstore, stored.highest_modseq) {
            (true, Some(stored_modseq)) => {
                (selected.highest_modseq != Some(stored_modseq)).then_some(FlagCheck::ChangedSince(stored_modseq))
            }
            _ => Some(FlagCheck::Range(low, high)),
        },
    };

    Plan {
        reset,
        new,
        new_from,
        flags,
        check_deletions: !first && known.is_some(),
    }
}

/// What syncing one mailbox changed.
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Changes {
    pub(crate) messages_added: usize,
    pub(crate) flag_changes: usize,
    pub(crate) messages_removed: usize,
    pub(crate) unreadable: usize,
}

pub(crate) async fn sync_mailbox(
    state: &State,
    session: &mut Session,
    mailbox: &Mailbox,
) -> Result<Changes, SyncError> {
    let mailbox_id = mailbox.id;
    let (known_uids, moving_out) = state
        .store
        .read(move |conn| {
            Ok((
                messages::uids(conn, mailbox_id)?,
                messages::moving_out_count(conn, mailbox_id)?,
            ))
        })
        .await?;
    let stored = Stored {
        uid_validity: mailbox.uid_validity.map(|v| v as u32),
        uid_next: mailbox.uid_next.map(|v| v as u32),
        highest_modseq: mailbox.highest_modseq.map(|v| v as u64),
        known: known_uids.first().copied().zip(known_uids.last().copied()),
    };
    // With QRESYNC the SELECT itself says what changed and vanished since the
    // last sync; otherwise (or on a first sync) it is a plain SELECT.
    let since = Since {
        uid_validity: stored.uid_validity.unwrap_or(0),
        modseq: stored.highest_modseq.unwrap_or(0),
        known: stored.known,
    };
    let resynced = session.select_since(&mailbox.remote_name, &since).await?;
    let selected = resynced.selected.clone();
    let mut plan = plan(
        &stored,
        &selected,
        session.has_capability("CONDSTORE"),
        state.limits.initial_window,
    );
    let mut changes = Changes {
        unreadable: resynced.skipped,
        ..Changes::default()
    };
    let mut flag_updates: Vec<FlagUpdate> = Vec::new();
    let mut removed: Vec<u32> = Vec::new();
    if resynced.resynced && !plan.reset {
        plan.flags = None;
        plan.check_deletions = false;
        flag_updates = resynced.changed;
        removed = known_uids
            .iter()
            .copied()
            .filter(|uid| resynced.vanished.iter().any(|(low, high)| (*low..=*high).contains(uid)))
            .collect();
    }

    let mut new = Vec::new();
    let mut new_unreadable = 0usize;
    match plan.new.clone() {
        // A first sync fetches thousands of headers in one range: slice it into
        // command-sized windows with a breath between them, so one huge answer
        // does not run out the command timeout on slower servers (Feishu's ran
        // out of two minutes).
        Some(MessageSet::Sequence(range)) => {
            let start = range.split(':').next().and_then(|s| s.parse().ok()).unwrap_or(1).max(1);
            let mut from = start;
            while from <= selected.exists {
                let to = from.saturating_add(499).min(selected.exists);
                let fetched = session
                    .fetch_headers(MessageSet::Sequence(format!("{from}:{to}")))
                    .await?;
                changes.unreadable += fetched.skipped;
                new_unreadable += fetched.skipped;
                new.extend(fetched.items.into_iter().filter(|m| m.uid >= plan.new_from));
                if to >= selected.exists {
                    break;
                }
                tokio::time::sleep(Duration::from_millis(200)).await;
                from = to + 1;
            }
        }
        Some(set) => {
            let fetched = session.fetch_headers(set).await?;
            changes.unreadable += fetched.skipped;
            new_unreadable += fetched.skipped;
            new = fetched
                .items
                .into_iter()
                .filter(|m| m.uid >= plan.new_from)
                .collect::<Vec<_>>();
        }
        None => {}
    }
    // A folder can hold messages the watermark never sees: servers whose
    // UIDNEXT does not count the copies they make (a move, or a change made in
    // webmail, lands below it), so `nothing_new` and the range above stay
    // silent while the folder holds more than we fetched. When its EXISTS has
    // grown past what we know, fetch its newest messages by sequence, so what
    // is missing lands.
    let known = known_uids.len() as u32;
    let expected = known.saturating_sub(moving_out);
    let missing = selected.exists.saturating_sub(expected);
    if missing > 0 && plan.new_from > 1 && selected.exists > 0 {
        let start = selected.exists.saturating_sub(missing.min(64) + 1) + 1;
        let fetched = session
            .fetch_headers(MessageSet::Sequence(format!("{start}:*")))
            .await?;
        changes.unreadable += fetched.skipped;
        new_unreadable += fetched.skipped;
        let known: std::collections::HashSet<u32> = known_uids.iter().copied().collect();
        for item in fetched.items {
            if known.contains(&item.uid) {
                continue; // the folder holds it already
            }
            if plan.new.is_some() && item.uid >= plan.new_from {
                continue; // the watermark fetch above has it
            }
            new.push(item);
        }
    }

    if let Some(check) = &plan.flags {
        let fetched = match check {
            FlagCheck::ChangedSince(modseq) => session.fetch_flags("1:*", Some(*modseq)).await?,
            FlagCheck::Range(low, high) => session.fetch_flags(&format!("{low}:{high}"), None).await?,
        };
        changes.unreadable += fetched.skipped;
        flag_updates = fetched.items;
    }

    if plan.check_deletions {
        let present: BTreeSet<u32> = session.uid_search_all().await?.into_iter().collect();
        // Self-heal any newer UIDs on the server that were missed by an earlier
        // sync (for example, skipped unreadable responses before a parser fix).
        if let Some(&known_max) = known_uids.last() {
            let fetched_uids: BTreeSet<u32> = new.iter().map(|m| m.uid).collect();
            let missed: Vec<u32> = present
                .range((known_max + 1)..)
                .copied()
                .filter(|uid| !fetched_uids.contains(uid))
                .collect();
            if !missed.is_empty() {
                let set = MessageSet::Uids(crate::backfill::uid_set(&missed));
                let recovered = session.fetch_headers(set).await?;
                new_unreadable += recovered.skipped;
                changes.unreadable += recovered.skipped;
                new.extend(recovered.items);
            }
        }
        let known: BTreeSet<u32> = if plan.reset {
            BTreeSet::new()
        } else {
            known_uids.iter().copied().collect()
        };
        removed = known
            .iter()
            .chain(new.iter().map(|m| &m.uid))
            .filter(|uid| !present.contains(uid))
            .copied()
            .collect();
    }

    let seen_modseq = new
        .iter()
        .filter_map(|m| m.modseq)
        .chain(flag_updates.iter().filter_map(|u| u.modseq))
        .max();
    let highest_uid = new.iter().map(|m| m.uid).chain(known_uids.last().copied()).max();
    let uid_next = if new_unreadable > 0 {
        highest_uid.map(|uid| uid + 1).or(stored.uid_next)
    } else {
        selected.uid_next.or(highest_uid.map(|uid| uid + 1))
    };
    let point = SyncPoint {
        uid_validity: selected.uid_validity,
        uid_next,
        // Dovecot can omit HIGHESTMODSEQ on a new mailbox (spike 07 §6).
        highest_modseq: selected.highest_modseq.or(seen_modseq).or(if plan.reset {
            None
        } else {
            stored.highest_modseq
        }),
        synced_at: now_ms(),
    };

    let records: Vec<NewMessage> = new
        .into_iter()
        .map(|m| NewMessage {
            uid: m.uid,
            modseq: m.modseq,
            flags: message_flags(m.flags),
            received_at: m.internal_date,
            size: m.size,
            headers: headers::parse(&m.header),
        })
        .collect();
    let flag_changes: Vec<FlagChange> = flag_updates
        .into_iter()
        .map(|u| FlagChange {
            uid: u.uid,
            modseq: u.modseq,
            flags: message_flags(u.flags),
        })
        .collect();
    let reset = plan.reset;
    let first_look = reset || stored.uid_validity.is_none();
    // New mail to tell of: what came into the inbox since the last look.
    let tell = (!first_look && mailbox.role == Some(Role::Inbox)).then(|| mailbox.account_id.clone());
    let new_uids: Vec<u32> = records.iter().map(|r| r.uid).collect();
    // The newest of what came in get their previews now; the backfill does the rest.
    let mut detail_uids = new_uids.clone();
    detail_uids.sort_unstable_by(|a, b| b.cmp(a));
    detail_uids.truncate(crate::details::AT_SYNC);
    let arrived: Vec<(String, Option<String>)> = records
        .iter()
        .filter_map(|r| {
            let id = r.headers.message_id.clone()?;
            Some((id, r.headers.from.as_ref().and_then(|p| p.address.clone())))
        })
        .collect();
    let committed = state
        .store
        .write(move |tx| {
            if reset {
                messages::clear(tx, mailbox_id)?;
            }
            let added = messages::upsert(tx, mailbox_id, &records)?;
            // Moves without COPYUID that waited here for their twin: what the
            // folder now holds has landed, and the rows it moved from go.
            messages::settle_moves(tx, mailbox_id)?;
            // Mail from blocked senders goes on to Junk.
            let junked = crate::actions::junk_blocked(tx, mailbox_id, &new_uids, now_ms())?;
            if let Some(account_id) = &tell
                && added > 0
            {
                regards_store::arrivals::add(tx, mailbox_id, account_id, &new_uids, now_ms())?;
            }
            // New mail (not a first look at the folder) from someone else ends
            // the snooze of its conversation.
            if added > 0 && !first_look {
                end_answered_snoozes(tx, mailbox_id, &arrived)?;
            }
            let flagged = messages::apply_flags(tx, mailbox_id, &flag_changes)?;
            let removed = messages::delete_uids(tx, mailbox_id, &removed)?;
            // Actions the server has not heard about yet win over its older flags (ADR-0010 §2).
            operations::reapply_pending(tx, mailbox_id, point.uid_validity)?;
            mailboxes::set_sync_point(tx, mailbox_id, point)?;
            Ok((added, flagged, removed, junked))
        })
        .await?;
    let (added, flagged, removed, junked) = committed.value;
    for account in junked {
        state.queue.wake_account(&account);
    }
    let _ = crate::details::fill(state, session, mailbox_id, &detail_uids).await;
    changes.messages_added = added;
    changes.flag_changes = flagged;
    changes.messages_removed = removed;
    if changes.unreadable > 0 {
        tracing::warn!(
            mailbox = mailbox_id,
            unreadable = changes.unreadable,
            "skipped unreadable server responses"
        );
    }
    Ok(changes)
}

/// New mail arrived: a message from someone else ends the snooze of its
/// conversation (ADR-0011 §3), and is the reply a reminder there waited for
/// (§4): the reminder goes, and one that came due leaves the inbox, where the
/// reply now is. The new message itself is unread, so it shows.
/// `arrived`: the new messages' Message-IDs and senders.
fn end_answered_snoozes(
    tx: &rusqlite::Transaction<'_>,
    mailbox_id: i64,
    arrived: &[(String, Option<String>)],
) -> Result<(), StoreError> {
    use regards_store::marks::{self, Mark};
    let Some(mailbox) = mailboxes::get(tx, mailbox_id)? else {
        return Ok(());
    };
    let Some(account) = accounts::get(tx, &mailbox.account_id)? else {
        return Ok(());
    };
    for (message_id, from) in arrived {
        if from
            .as_deref()
            .is_some_and(|from| from.eq_ignore_ascii_case(&account.email))
        {
            continue; // My own follow-up does not count.
        }
        for snoozed in marks::snoozed_in_thread_of(tx, &account.id, message_id)? {
            marks::set(tx, &account.id, &snoozed, Mark::Snoozed, None)?;
            marks::set(tx, &account.id, &snoozed, Mark::SnoozeQuiet, None)?;
        }
        for waiting in marks::reminders_in_thread_of(tx, &account.id, message_id)? {
            let came_due = marks::get(tx, &account.id, &waiting)?.reminded_at.is_some();
            marks::set(tx, &account.id, &waiting, Mark::Remind, None)?;
            if came_due {
                marks::set(tx, &account.id, &waiting, Mark::Reminded, None)?;
                marks::set(tx, &account.id, &waiting, Mark::Surfaced, None)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn message_flags(flags: Flags) -> MessageFlags {
    MessageFlags {
        seen: flags.seen,
        answered: flags.answered,
        flagged: flags.flagged,
        draft: flags.draft,
        deleted: flags.deleted,
        keywords: flags.keywords,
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

    fn selected(uid_validity: u32, uid_next: u32, modseq: Option<u64>, exists: u32) -> Selected {
        Selected {
            uid_validity,
            uid_next: Some(uid_next),
            highest_modseq: modseq,
            exists,
        }
    }

    const NEVER_SYNCED: Stored = Stored {
        uid_validity: None,
        uid_next: None,
        highest_modseq: None,
        known: None,
    };

    #[test]
    fn a_first_sync_fetches_the_newest_window_and_nothing_else() {
        let plan = plan(&NEVER_SYNCED, &selected(7, 5001, Some(9), 5000), true, 2000);
        assert_eq!(plan.new, Some(MessageSet::Sequence("3001:*".into())));
        assert_eq!((plan.flags, plan.check_deletions, plan.reset), (None, false, false));

        let small = super::plan(&NEVER_SYNCED, &selected(7, 4, None, 3), false, 2000);
        assert_eq!(small.new, Some(MessageSet::Sequence("1:*".into())));

        let empty = super::plan(&NEVER_SYNCED, &selected(7, 1, None, 0), false, 2000);
        assert_eq!(empty.new, None);
    }

    #[test]
    fn a_later_sync_fetches_new_uids_and_checks_flags_and_deletions() {
        let stored = Stored {
            uid_validity: Some(7),
            uid_next: Some(101),
            highest_modseq: Some(50),
            known: Some((1, 100)),
        };
        let with_condstore = plan(&stored, &selected(7, 105, Some(60), 104), true, 2000);
        assert_eq!(with_condstore.new, Some(MessageSet::Uids("101:*".into())));
        assert_eq!(with_condstore.new_from, 101);
        assert_eq!(with_condstore.flags, Some(FlagCheck::ChangedSince(50)));
        assert!(with_condstore.check_deletions);

        // Without CONDSTORE (Infomaniak before login), flags are re-read for the stored range.
        let without = plan(&stored, &selected(7, 105, None, 104), false, 2000);
        assert_eq!(without.flags, Some(FlagCheck::Range(1, 100)));
    }

    #[test]
    fn nothing_new_and_an_unchanged_modseq_skip_those_fetches() {
        let stored = Stored {
            uid_validity: Some(7),
            uid_next: Some(101),
            highest_modseq: Some(50),
            known: Some((1, 100)),
        };
        let plan = plan(&stored, &selected(7, 101, Some(50), 100), true, 2000);
        assert_eq!((plan.new, plan.flags), (None, None));
        assert!(
            plan.check_deletions,
            "expunges do not always change HIGHESTMODSEQ visibly"
        );
    }

    #[test]
    fn a_new_uidvalidity_starts_the_mailbox_over() {
        let stored = Stored {
            uid_validity: Some(7),
            uid_next: Some(101),
            highest_modseq: Some(50),
            known: Some((1, 100)),
        };
        let plan = plan(&stored, &selected(8, 4, Some(3), 3), true, 2000);
        assert!(plan.reset);
        assert_eq!(plan.new, Some(MessageSet::Sequence("1:*".into())));
        assert_eq!((plan.flags, plan.check_deletions), (None, false));
    }

    #[test]
    fn a_push_failure_shows_until_the_connection_waits_for_mail_again() {
        let tracker = Tracker::new(Arc::new(Feed::new(0)));
        tracker.note_push_error("a", "could not connect");
        let state = tracker.get("a");
        assert_eq!(state.push_error.as_deref(), Some("could not connect"));
        assert!(!state.push_active);
        tracker.set_push("a", true);
        let state = tracker.get("a");
        assert!(state.push_active && state.push_error.is_none());
        // Stopping (an IDLE refresh, the account removed) is no failure.
        tracker.set_push("a", false);
        assert!(tracker.get("a").push_error.is_none());
    }
}
