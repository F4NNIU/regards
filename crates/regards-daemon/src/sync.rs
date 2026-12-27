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
use regards_imap::{
    Auth, FetchedHeaders, FlagUpdate, Flags, ImapError, ImapServer, MessageSet, SearchTerm, Selected, Session, Since,
};
use regards_ipc::protocol::SyncState;
use regards_store::StoreError;
use regards_store::accounts;
use regards_store::mailboxes::{self, Mailbox, Reconciled, RemoteMailbox, SyncPoint};
use regards_store::messages::{self, FlagChange, MessageFlags, NewMessage};
use regards_store::operations;
use regards_vault::SecretKey;
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex};
use std::time::{SystemTime, UNIX_EPOCH};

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
    #[error("the account has no {role} folder, and the server would not make one: {why}")]
    NoFolder { role: &'static str, why: String },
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
    /// Folders the server would not open.
    pub folders_refused: usize,
}

/// Sync progress per account, for the UI. Every change is announced on the feed.
pub(crate) struct Tracker {
    states: Mutex<HashMap<String, SyncState>>,
    feed: Arc<Feed>,
    /// Per mailbox: its UIDVALIDITY and the UIDs a heal fetched and could not
    /// read. Not asked for again until the daemon restarts.
    unreadable: Mutex<HashMap<i64, (u32, BTreeSet<u32>)>>,
    /// Mailboxes whose missing mail was looked for in this daemon run.
    looked_for_missing: Mutex<std::collections::HashSet<i64>>,
    /// One lock per mailbox: see [`Tracker::hold_folder`].
    folders: Mutex<HashMap<i64, Arc<tokio::sync::Mutex<()>>>>,
}

impl Tracker {
    pub(crate) fn new(feed: Arc<Feed>) -> Self {
        Self {
            states: Mutex::default(),
            feed,
            unreadable: Mutex::default(),
            looked_for_missing: Mutex::default(),
            folders: Mutex::default(),
        }
    }

    /// Wait until no one else works on `mailbox_id`, and keep it until the
    /// guard is dropped: one sync of a folder at a time (push, Check for mail,
    /// the queue and the outbox each sync folders), and no sync while the
    /// queue sends a change to it (#502). Two syncs at once both stored what
    /// had come in, and both told of it. A sync that read the flags before
    /// the queue sent a change, and saved them once the change was done
    /// (nothing pending left to put back over them), undid it here.
    pub(crate) async fn hold_folder(&self, mailbox_id: i64) -> tokio::sync::OwnedMutexGuard<()> {
        let lock = Arc::clone(
            self.folders
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .entry(mailbox_id)
                .or_default(),
        );
        lock.lock_owned().await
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

    /// The UIDs of `mailbox_id` a heal could not read, at `uid_validity`.
    fn unreadable(&self, mailbox_id: i64, uid_validity: u32) -> BTreeSet<u32> {
        let known = self.unreadable.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        match known.get(&mailbox_id) {
            Some((validity, uids)) if *validity == uid_validity => uids.clone(),
            _ => BTreeSet::new(),
        }
    }

    /// Whether this is the first time in this daemon run that `mailbox_id`'s
    /// missing mail is looked for.
    fn first_look_for_missing(&self, mailbox_id: i64) -> bool {
        self.looked_for_missing
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .insert(mailbox_id)
    }

    fn note_unreadable(&self, mailbox_id: i64, uid_validity: u32, uids: impl IntoIterator<Item = u32>) {
        let mut known = self.unreadable.lock().unwrap_or_else(|poisoned| poisoned.into_inner());
        let entry = known
            .entry(mailbox_id)
            .or_insert_with(|| (uid_validity, BTreeSet::new()));
        if entry.0 != uid_validity {
            *entry = (uid_validity, BTreeSet::new());
        }
        entry.1.extend(uids);
    }
}

/// A sync under way, over when dropped.
struct Running<'a> {
    tracker: &'a Tracker,
    account_id: &'a str,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.tracker.release(self.account_id);
    }
}

/// Sync one account. Returns `None` if a sync of it is already running.
pub(crate) async fn sync_account(state: &State, account_id: &str) -> Option<Result<Summary, SyncError>> {
    if !state.sync.start(account_id) {
        return None;
    }
    // Not left "running" if this stops short (a panic, a caller that went
    // away): the account would never sync again.
    let running = Running {
        tracker: &state.sync,
        account_id,
    };
    let outcome = run(state, account_id).await;
    match &outcome {
        Ok(summary) => tracing::info!(account = %account_id, ?summary, "account synced"),
        Err(error) => tracing::warn!(account = %account_id, %error, "account sync failed"),
    }
    std::mem::forget(running);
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

/// Sync an account in the background, then keep a push connection open for
/// it. Also when this sync failed (Regards started before the network was up,
/// say): the push connection is what tries again until the server answers,
/// and it catches up then ([`crate::push`]).
pub(crate) fn spawn_one(state: Arc<State>, account_id: String) {
    tokio::spawn(async move {
        let outcome = sync_account(&state, &account_id).await;
        if let Some(Err(SyncError::NoAccount)) = outcome {
            return;
        }
        state.watchers.start(&state, &account_id);
        if let Some(Ok(_)) = outcome {
            // One already there may be waiting to try again (signed in again).
            state.watchers.reconnect_now();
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
    // Sent, Trash, Archive … the account has none of: made now.
    if let Some(again) = crate::special::make_missing(state, session, account_id, None).await? {
        summary.mailboxes.added += again.added;
        summary.mailboxes.updated += again.updated;
    }
    let id = account_id.to_owned();
    let mailboxes = state.store.read(move |conn| mailboxes::list(conn, &id)).await?;
    for mailbox in mailboxes.into_iter().filter(|m| m.selectable && Some(m.id) != except) {
        let changes = match sync_mailbox(state, session, &mailbox).await {
            Ok(changes) => changes,
            // One folder the server will not open (no right to read it, a
            // damaged one) does not keep the others from syncing.
            Err(SyncError::Imap(ImapError::Refused(reason))) if mailbox.role != Some(Role::Inbox) => {
                tracing::warn!(account = %account_id, mailbox = mailbox.id, %reason, "folder not synced");
                summary.folders_refused += 1;
                continue;
            }
            Err(error) => return Err(error),
        };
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

/// How many messages moved here without a new UID one sync looks for: one
/// UID SEARCH each. More wait for the next sync.
const MOVED_LOOKUPS: usize = 50;

/// How many of what those searches found, not stored yet, one sync fetches.
const MOVED_FETCH: usize = 200;

/// How many missing messages one sync fetches again ([`missing_uids`]).
const HEAL_FETCH: usize = 200;

/// UIDs the server has, from the oldest stored one up, that this folder
/// lacks and this sync did not fetch: responses an earlier sync or backfill
/// skipped as unreadable (QQ Mail's dates, before `regards_imap` fixed them).
/// Rows go only once the server says a message is gone, so nothing removed
/// here comes back. The newest `limit`, ascending; not those in `skip`,
/// which stayed unreadable.
///
/// Only below `below`, where this sync's look at new mail ended: mail that
/// came in after it (while this sync fetched, between its FETCH and its
/// UID SEARCH) is the next sync's new mail. Fetched here, it was stored as
/// mail come in long ago: never told of, nor sorted by the rules.
fn missing_uids(
    present: &BTreeSet<u32>,
    known: &BTreeSet<u32>,
    fetched: &BTreeSet<u32>,
    skip: &BTreeSet<u32>,
    below: u32,
    limit: usize,
) -> Vec<u32> {
    let Some(&oldest) = known.first() else {
        return Vec::new();
    };
    if below <= oldest {
        return Vec::new();
    }
    let mut missing: Vec<u32> = present
        .range(oldest..below)
        .rev()
        .filter(|uid| !known.contains(uid) && !fetched.contains(uid) && !skip.contains(uid))
        .take(limit)
        .copied()
        .collect();
    missing.reverse();
    missing
}

/// Where the next sync starts: the server's UIDNEXT, or past the newest UID
/// seen if that is higher. A response skipped as unreadable does not hold it
/// back: [`missing_uids`] fetches that message again.
fn next_uid(server: Option<u32>, highest_seen: Option<u32>) -> Option<u32> {
    server.max(highest_seen.map(|uid| uid.saturating_add(1)))
}

pub(crate) async fn sync_mailbox(
    state: &State,
    session: &mut Session,
    mailbox: &Mailbox,
) -> Result<Changes, SyncError> {
    let mailbox_id = mailbox.id;
    let _held = state.sync.hold_folder(mailbox_id).await;
    // As the sync before this one left it: the caller's copy may be older.
    let Some(mailbox) = state.store.read(move |conn| mailboxes::get(conn, mailbox_id)).await? else {
        return Ok(Changes::default());
    };
    let mailbox = &mailbox;
    let known_uids = state.store.read(move |conn| messages::uids(conn, mailbox_id)).await?;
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
    if let Some(set) = plan.new.clone() {
        let fetched = session.fetch_headers(set).await?;
        changes.unreadable += fetched.skipped;
        new = fetched
            .items
            .into_iter()
            .filter(|m| m.uid >= plan.new_from)
            .collect::<Vec<_>>();
    }

    // Messages moved here without a new UID (no COPYUID) wait for this sync,
    // but the server may never count them as new here (#353): look for them
    // by Message-ID. They were moved, not received: they are no news, end no
    // snooze and do not go to Junk.
    let mut moved_here = Vec::new();
    if !plan.reset {
        let awaited = state
            .store
            .read(move |conn| messages::awaited_in(conn, mailbox_id))
            .await?;
        let mut found = BTreeSet::new();
        for id in awaited.into_iter().take(MOVED_LOOKUPS) {
            match session.uid_search(&[SearchTerm::MessageId(id)]).await {
                // Servers find parts of IDs too (Dovecot: a longer one ending
                // like it). Only an exact Message-ID takes a waiting row's place
                // (`upsert`); the rest was in this folder anyway.
                Ok(uids) => found.extend(uids.into_iter().filter(|uid| known_uids.binary_search(uid).is_err())),
                // No HEADER search here, or an ID it cannot take: it waits on.
                Err(ImapError::Refused(_) | ImapError::Protocol(_)) => {}
                Err(error) => return Err(error.into()),
            }
        }
        for m in &new {
            found.remove(&m.uid);
        }
        if !found.is_empty() {
            // The newest: where a moved message goes.
            let mut uids: Vec<u32> = found.into_iter().rev().take(MOVED_FETCH).collect();
            uids.sort_unstable();
            let fetched = session
                .fetch_headers(MessageSet::Uids(crate::backfill::uid_set(&uids)))
                .await?;
            changes.unreadable += fetched.skipped;
            moved_here = fetched.items;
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

    // Messages an earlier sync skipped as unreadable, fetched again. The
    // deletion check lists the server's UIDs anyway; with QRESYNC (which says
    // what vanished) they are listed for this once a daemon run, and after a
    // sync that skipped a response.
    let mut healed = Vec::new();
    let look_for_missing = plan.check_deletions
        || (!plan.reset
            && stored.known.is_some()
            && (changes.unreadable > 0 || state.sync.first_look_for_missing(mailbox_id)));
    if look_for_missing {
        let present: BTreeSet<u32> = session.uid_search_all().await?.into_iter().collect();
        let known: BTreeSet<u32> = if plan.reset {
            BTreeSet::new()
        } else {
            known_uids.iter().copied().collect()
        };
        if plan.check_deletions {
            removed = known
                .iter()
                .chain(new.iter().map(|m| &m.uid))
                .filter(|uid| !present.contains(uid))
                .copied()
                .collect();
        }
        let fetched: BTreeSet<u32> = new.iter().chain(&moved_here).map(|m| m.uid).collect();
        let skip = state.sync.unreadable(mailbox_id, selected.uid_validity);
        // Where the next sync starts looking for new mail (the sync point
        // below): the UIDNEXT this one's SELECT gave, or past the newest UID
        // it fetched or had.
        let below = next_uid(
            selected.uid_next,
            new.iter()
                .chain(&moved_here)
                .map(|m| m.uid)
                .chain(known.last().copied())
                .max(),
        )
        .unwrap_or(u32::MAX);
        let missing = missing_uids(&present, &known, &fetched, &skip, below, HEAL_FETCH);
        if !missing.is_empty() {
            let got = session
                .fetch_headers(MessageSet::Uids(crate::backfill::uid_set(&missing)))
                .await?;
            changes.unreadable += got.skipped;
            let read: BTreeSet<u32> = got.items.iter().map(|m| m.uid).collect();
            state.sync.note_unreadable(
                mailbox_id,
                selected.uid_validity,
                missing.iter().copied().filter(|uid| !read.contains(uid)),
            );
            healed = got.items;
        }
    }

    let seen_modseq = new
        .iter()
        .filter_map(|m| m.modseq)
        .chain(flag_updates.iter().filter_map(|u| u.modseq))
        .max();
    // After a reset the stored UIDs belong to the old UIDVALIDITY.
    let highest_uid = new
        .iter()
        .chain(&moved_here)
        .chain(&healed)
        .map(|m| m.uid)
        .chain(known_uids.last().copied().filter(|_| !plan.reset))
        .max();
    let point = SyncPoint {
        uid_validity: selected.uid_validity,
        uid_next: next_uid(selected.uid_next, highest_uid),
        // Dovecot can omit HIGHESTMODSEQ on a new mailbox (spike 07 §6).
        highest_modseq: selected.highest_modseq.or(seen_modseq).or(if plan.reset {
            None
        } else {
            stored.highest_modseq
        }),
        synced_at: now_ms(),
    };

    let record = |m: FetchedHeaders| NewMessage {
        uid: m.uid,
        modseq: m.modseq,
        flags: message_flags(m.flags),
        received_at: m.internal_date,
        size: m.size,
        headers: headers::parse(&m.header),
    };
    let records: Vec<NewMessage> = new.into_iter().map(record).collect();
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
    // Mail fetched again came in long ago: it is no news, but it still goes
    // to Junk from a blocked sender.
    let junk_uids: Vec<u32> = new_uids.iter().copied().chain(healed.iter().map(|m| m.uid)).collect();
    // Stored with the rest, each in place of the row that waited for it (`upsert`).
    let mut records = records;
    records.extend(moved_here.into_iter().map(record));
    records.extend(healed.into_iter().map(record));
    // Folder rules sort new inbox mail, like a notice (not a first look, and
    // not mail fetched again: that came in long ago).
    let sort = tell.is_some();
    let new_ids: Vec<String> = arrived.iter().map(|(id, _)| id.clone()).collect();
    let committed = state
        .store
        .write(move |tx| {
            if reset {
                messages::clear(tx, mailbox_id)?;
            }
            // What another folder holds was put in the inbox, not sent to it:
            // read before `upsert` takes the place of rows that waited for it.
            let held = if sort {
                regards_store::rules::held_elsewhere(tx, mailbox_id, &new_ids)?
            } else {
                Default::default()
            };
            // What this sync stores for the first time. A row there already
            // (stored by a sync that ran meanwhile, or moved here with its
            // new UID) was told of then, or is no news.
            let fresh = if tell.is_some() {
                messages::not_stored(tx, mailbox_id, &new_uids)?
            } else {
                Vec::new()
            };
            let added = messages::upsert(tx, mailbox_id, &records)?;
            let flagged = messages::apply_flags(tx, mailbox_id, &flag_changes)?;
            let removed = messages::delete_uids(tx, mailbox_id, &removed)?;
            // Actions the server has not heard about yet win over its older flags (ADR-0010 §2).
            operations::reapply_pending(tx, mailbox_id, point.uid_validity)?;
            mailboxes::set_sync_point(tx, mailbox_id, point)?;
            // Mail from blocked senders goes on to Junk, mail fetched again
            // included; folder rules sort what remains of the new inbox mail.
            let now = now_ms();
            let mut to_wake = crate::actions::junk_blocked(tx, mailbox_id, &junk_uids, now)?;
            if sort {
                to_wake.extend(crate::rules::apply_new(tx, mailbox_id, &new_uids, &held, now)?);
            }
            if let Some(account_id) = &tell
                && !fresh.is_empty()
            {
                regards_store::arrivals::add(tx, mailbox_id, account_id, &fresh, now)?;
            }
            // New mail (not a first look at the folder) from someone else ends
            // the snooze of its conversation.
            if added > 0 && !first_look {
                end_answered_snoozes(tx, mailbox_id, &arrived)?;
            }
            Ok((added, flagged, removed, to_wake))
        })
        .await?;
    let (added, flagged, removed, to_wake) = committed.value;
    for account in to_wake {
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

    fn uids(list: &[u32]) -> BTreeSet<u32> {
        list.iter().copied().collect()
    }

    #[test]
    fn an_unreadable_newest_message_does_not_hold_the_next_sync_back_and_is_fetched_again() {
        // UID 4 came back unreadable: the next sync still starts at the server's UIDNEXT…
        assert_eq!(next_uid(Some(5), Some(3)), Some(5));
        // …and the deletion check finds 4 missing and fetches it.
        let (present, known) = (uids(&[1, 2, 3, 4]), uids(&[1, 2, 3]));
        let none = BTreeSet::new();
        assert_eq!(missing_uids(&present, &known, &none, &none, 5, 200), vec![4]);
        // Once it stayed unreadable, not again until the daemon restarts.
        assert_eq!(
            missing_uids(&present, &known, &none, &uids(&[4]), 5, 200),
            Vec::<u32>::new()
        );
        // A server whose UIDNEXT says less than it gave (#353) is not asked for them twice.
        assert_eq!(next_uid(Some(3), Some(7)), Some(8));
        assert_eq!(next_uid(None, Some(7)), Some(8));
    }

    #[test]
    fn missing_mail_is_looked_for_from_the_oldest_stored_message_up_newest_first() {
        let present = uids(&(1..=10).collect::<Vec<_>>());
        let known = uids(&[5, 6, 8]);
        let none = BTreeSet::new();
        // 1 to 4 are older than what is stored: the backfill's, not missing.
        assert_eq!(missing_uids(&present, &known, &none, &none, 11, 200), vec![7, 9, 10]);
        // What this sync fetched already is not fetched twice.
        assert_eq!(missing_uids(&present, &known, &uids(&[10]), &none, 11, 200), vec![7, 9]);
        // A bounded batch, the newest first.
        assert_eq!(missing_uids(&present, &known, &none, &none, 11, 2), vec![9, 10]);
        // Nothing stored (a first sync, a reset): nothing is missing.
        assert_eq!(
            missing_uids(&present, &BTreeSet::new(), &none, &none, 11, 200),
            Vec::<u32>::new()
        );
    }

    // #502: mail that came in while a sync fetched (after its FETCH, before
    // its UID SEARCH) was fetched as missing, stored as mail come in long
    // ago, and never told of: the next sync found nothing new.
    #[test]
    fn mail_that_comes_in_during_a_sync_is_left_for_the_next_one_as_new_mail() {
        // 1 to 3 stored; the SELECT said UIDNEXT 5 and the FETCH of 4:* gave 4;
        // 5 and 6 came in before the UID SEARCH listed the folder.
        let present = uids(&[1, 2, 3, 4, 5, 6]);
        let none = BTreeSet::new();
        let below = next_uid(Some(5), Some(4)).unwrap();
        assert_eq!(below, 5, "where the next sync starts");
        assert_eq!(
            missing_uids(&present, &uids(&[1, 2, 3]), &uids(&[4]), &none, below, 200),
            Vec::<u32>::new()
        );
        // A message an earlier sync could not read is still fetched again.
        assert_eq!(
            missing_uids(&present, &uids(&[1, 3]), &uids(&[4]), &none, below, 200),
            vec![2]
        );
        // Nothing below the oldest stored message: nothing to look for.
        assert_eq!(
            missing_uids(&present, &uids(&[5, 6]), &none, &none, 4, 200),
            Vec::<u32>::new()
        );
    }

    #[test]
    fn a_first_sync_where_nothing_was_readable_still_stores_where_the_next_one_starts() {
        // Nothing fetched, nothing stored: the server's UIDNEXT, so the next
        // sync is not a first sync again.
        assert_eq!(next_uid(Some(50), None), Some(50));
        assert_eq!(next_uid(None, None), None);
    }

    #[test]
    fn the_tracker_forgets_unreadable_uids_when_the_mailbox_is_reset() {
        let tracker = Tracker::new(Arc::new(Feed::new(0)));
        tracker.note_unreadable(1, 7, [4, 9]);
        assert_eq!(tracker.unreadable(1, 7), uids(&[4, 9]));
        assert_eq!(tracker.unreadable(2, 7), BTreeSet::new());
        // A new UIDVALIDITY: the old UIDs mean nothing.
        assert_eq!(tracker.unreadable(1, 8), BTreeSet::new());
        tracker.note_unreadable(1, 8, [2]);
        assert_eq!(tracker.unreadable(1, 8), uids(&[2]));
        assert_eq!(tracker.unreadable(1, 7), BTreeSet::new());
    }

    // #502: two syncs of one folder at once both told of what had come in.
    #[tokio::test]
    async fn a_folder_is_worked_on_by_one_at_a_time_others_meanwhile() {
        use std::time::Duration;
        let tracker = Arc::new(Tracker::new(Arc::new(Feed::new(0))));
        let first = tracker.hold_folder(1).await;
        // Another folder is free.
        let other = tokio::time::timeout(Duration::from_secs(1), tracker.hold_folder(2)).await;
        assert!(other.is_ok(), "another folder waits for nothing");
        // The same folder waits until the first lets it go, then has it.
        let waiting = tokio::spawn({
            let tracker = Arc::clone(&tracker);
            async move { tracker.hold_folder(1).await }
        });
        tokio::time::sleep(Duration::from_millis(50)).await;
        assert!(!waiting.is_finished(), "the same folder waits");
        drop(first);
        let second = tokio::time::timeout(Duration::from_secs(1), waiting).await;
        assert!(second.is_ok(), "free again once let go");
    }

    #[test]
    fn with_qresync_missing_mail_is_looked_for_once_a_daemon_run() {
        let tracker = Tracker::new(Arc::new(Feed::new(0)));
        assert!(tracker.first_look_for_missing(1));
        assert!(!tracker.first_look_for_missing(1));
        assert!(tracker.first_look_for_missing(2));
    }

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
    fn a_sync_that_stops_short_does_not_stay_running() {
        let tracker = Tracker::new(Arc::new(Feed::new(0)));
        assert!(tracker.start("a"));
        assert!(!tracker.start("a"));
        drop(Running {
            tracker: &tracker,
            account_id: "a",
        });
        assert!(tracker.start("a"));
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
