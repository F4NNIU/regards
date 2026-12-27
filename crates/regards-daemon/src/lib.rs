//! The Regards daemon (ADR-0005).
//!
//! One daemon runs per data directory, normally one per OS user. It is the only
//! process that owns the user's mail data; the desktop app, the CLI and the MCP
//! server talk to it over the local API (ADR-0006).

mod access;
mod access_requests;
mod accounts;
mod actions;
mod agents;
mod assistant;
mod attachments;
mod audit;
mod backfill;
mod cleanup;
mod compose;
mod contacts;
mod context;
mod details;
mod discover;
mod draft_sync;
mod erase;
mod feed;
mod files;
mod folders;
mod holds;
mod identities;
mod invitations;
mod labels;
mod limits;
mod mail;
mod notes;
mod notices;
mod oauth;
mod people;
mod prefetch;
mod push;
mod queue;
mod reader;
mod routes;
mod rules;
mod saved;
mod scheduler;
mod search;
mod sender;
mod session;
mod signatures;
mod smart;
mod special;
mod sync;
mod templates;
mod unsubscribe;
mod voice;

pub use erase::without_daemon as erase_without_daemon;
pub use oauth::OauthApp;
use regards_core::paths::DataDirs;
use regards_imap::TlsOptions;
use regards_ipc::UiToken;
use regards_ipc::endpoint::Endpoint;
use regards_ipc::transport::Listener;
use regards_store::blobs::Blobs;
use regards_store::{Store, StoreError};
use regards_vault::Vault;
use std::fs::{File, TryLockError};
use std::future::Future;
use std::io;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::{OnceCell, watch};

/// Errors starting the daemon.
#[derive(Debug, thiserror::Error)]
pub enum DaemonError {
    #[error("another Regards daemon is already running for {0}")]
    AlreadyRunning(PathBuf),
    #[error("could not prepare the data directory {path}: {source}")]
    DataDir { path: PathBuf, source: io::Error },
    #[error("could not listen on {endpoint}: {source}")]
    Listen { endpoint: String, source: io::Error },
    #[error("could not open the mail database: {0}")]
    Store(#[from] StoreError),
    #[error("the system credential store kept a password, so nothing was removed: {0}")]
    Credentials(String),
}

/// The data directory's lock, which one daemon holds at a time.
pub(crate) fn take_lock(dirs: &DataDirs) -> Result<File, DaemonError> {
    let data_error = |source| DaemonError::DataDir {
        path: dirs.data().to_path_buf(),
        source,
    };
    let lock = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(dirs.lock_file())
        .map_err(data_error)?;
    match lock.try_lock() {
        Ok(()) => Ok(lock),
        Err(TryLockError::WouldBlock) => Err(DaemonError::AlreadyRunning(dirs.data().to_path_buf())),
        Err(TryLockError::Error(source)) => Err(data_error(source)),
    }
}

/// Shared state of a running daemon.
pub(crate) struct State {
    pub(crate) started: Instant,
    pub(crate) stop: watch::Sender<bool>,
    /// The desktop bridge's per-launch secret, when one was handed off.
    pub(crate) ui_token: Option<UiToken>,
    /// Where this instance keeps everything.
    pub(crate) dirs: DataDirs,
    /// The mail database.
    pub(crate) store: Store,
    /// Every agent at once: on or off, and sent away (Settings › Agents).
    pub(crate) agents: agents::Gate,
    /// How much agents may ask, all their connections together.
    pub(crate) agent_limits: std::sync::Mutex<limits::Limits>,
    /// The credential store, opened on first use so a missing Secret Service
    /// on Linux does not stop the daemon from starting.
    pub(crate) vault: OnceCell<Result<Vault, String>>,
    /// Signing in with Microsoft and Google (ADR-0018).
    pub(crate) oauth: oauth::Oauth,
    /// Downloading recent inbox mail ahead, when on.
    pub(crate) prefetch: prefetch::Prefetch,
    /// Syncing the contacts servers (ADR-0022).
    pub(crate) contacts: contacts::Contacts,
    /// Which certificates IMAP and SMTP connections trust.
    pub(crate) tls: TlsOptions,
    /// The connections opened messages are read over.
    pub(crate) readers: reader::Readers,
    /// Sync progress per account.
    pub(crate) sync: sync::Tracker,
    /// The IDLE connections, one per account.
    pub(crate) watchers: push::Watchers,
    /// Change notifications for subscribed clients (ADR-0007).
    pub(crate) feed: Arc<feed::Feed>,
    /// Downloaded messages (ADR-0008).
    pub(crate) blobs: Blobs,
    /// The attachments of the messages opened last, parsed once.
    pub(crate) attachments: attachments::Recent,
    /// Runners sending queued actions to the servers (ADR-0010).
    pub(crate) queue: queue::Queue,
    /// Tasks fetching older mail, one per account.
    pub(crate) backfills: backfill::Backfills,
    /// Sends what is queued in the outbox (ADR-0010 §3).
    pub(crate) outbox: sender::Outbox,
    /// Sent, Trash, Archive … folders made for accounts that lacked them.
    pub(crate) special: special::SpecialFolders,
    /// Brings snoozed messages back when their time comes (ADR-0011).
    pub(crate) scheduler: scheduler::Scheduler,
    pub(crate) limits: SyncLimits,
    /// A scheduled send found later than this is held for the person.
    pub(crate) late_send_grace: Duration,
    /// The wait after a Sent copy is first refused; it doubles after each
    /// refusal (`sender::FIRST_RETRY`; shorter in tests).
    pub(crate) copy_retry: Duration,
    /// How often drafts are synced with the server's Drafts folder, and how
    /// long a draft is left alone before it is.
    pub(crate) draft_pace: (Duration, Duration),
}

/// How much mail is fetched at a time (ADR-0009).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SyncLimits {
    /// The first sync of a folder fetches this many of its newest messages.
    pub initial_window: u32,
    /// Older messages are then fetched in the background, this many at a time.
    pub backfill_batch: u32,
    /// While push waits on the inbox, the other folders (Sent from the
    /// phone, folders filled by server rules) are synced this often.
    pub folders_every: Duration,
}

impl Default for SyncLimits {
    fn default() -> Self {
        Self {
            initial_window: 2000,
            backfill_batch: 500,
            folders_every: Duration::from_secs(5 * 60),
        }
    }
}

/// A daemon that holds its data-directory lock and is listening, but not yet serving.
pub struct Daemon {
    dirs: DataDirs,
    endpoint: Endpoint,
    listener: Listener,
    lock: File,
    store: Store,
    ui_token: Option<UiToken>,
    vault: Option<Vault>,
    tls: TlsOptions,
    oauth_apps: Vec<OauthApp>,
    limits: SyncLimits,
    late_send_grace: Duration,
    copy_retry: Duration,
    draft_pace: (Duration, Duration),
}

/// A scheduled send found more than this late, because the computer was off
/// or asleep at its time, waits for the person instead of going out unasked:
/// a "Monday 9:00" message may no longer fit at 15:00 (ADR-0011 §2).
pub const DEFAULT_LATE_SEND_GRACE: Duration = Duration::from_secs(60 * 60);

impl Daemon {
    /// Take the data-directory lock and start listening.
    ///
    /// Fails with [`DaemonError::AlreadyRunning`] when another daemon owns `dirs`.
    pub async fn bind(dirs: DataDirs) -> Result<Self, DaemonError> {
        let data_error = |source| DaemonError::DataDir {
            path: dirs.data().to_path_buf(),
            source,
        };
        std::fs::create_dir_all(dirs.data()).map_err(data_error)?;
        restrict_to_owner(dirs.data()).map_err(data_error)?;

        let lock = take_lock(&dirs)?;

        // Asked to remove everything last time: done before anything is opened.
        erase::finish(&dirs);

        // Only the lock holder opens the database, so two daemons never migrate it at once.
        let store = Store::open(&dirs).await?;

        let endpoint = Endpoint::for_dirs(&dirs);
        let listener = Listener::bind(&endpoint).await.map_err(|source| DaemonError::Listen {
            endpoint: endpoint.to_string(),
            source,
        })?;
        Ok(Self {
            dirs,
            endpoint,
            listener,
            lock,
            store,
            ui_token: None,
            vault: None,
            tls: default_tls(),
            oauth_apps: OauthApp::configured(),
            limits: SyncLimits::default(),
            late_send_grace: DEFAULT_LATE_SEND_GRACE,
            copy_retry: sender::FIRST_RETRY,
            draft_pace: (Duration::from_secs(10), Duration::from_secs(5)),
        })
    }

    /// Grant the `ui` principal to connections that present `token` (ADR-0006).
    /// Without a token, every connection is an `agent`.
    pub fn with_ui_token(mut self, token: UiToken) -> Self {
        self.ui_token = Some(token);
        self
    }

    /// Use this credential store instead of the operating system's (tests).
    pub fn with_vault(mut self, vault: Vault) -> Self {
        self.vault = Some(vault);
        self
    }

    /// Trust these certificates for IMAP and SMTP instead of the defaults (tests).
    pub fn with_tls(mut self, tls: TlsOptions) -> Self {
        self.tls = tls;
        self
    }

    /// Sign in with these apps instead of those the environment or this
    /// build gives (tests).
    pub fn with_oauth_apps(mut self, apps: Vec<OauthApp>) -> Self {
        self.oauth_apps = apps;
        self
    }

    /// Fetch mail in other amounts (tests).
    pub fn with_sync_limits(mut self, limits: SyncLimits) -> Self {
        self.limits = limits;
        self
    }

    /// Hold scheduled sends found later than this, instead of after
    /// [`DEFAULT_LATE_SEND_GRACE`].
    pub fn with_late_send_grace(mut self, grace: Duration) -> Self {
        self.late_send_grace = grace;
        self
    }

    /// Wait `first` after a Sent copy is first refused, doubling after each
    /// refusal (tests; 5 s otherwise).
    pub fn with_copy_retry(mut self, first: Duration) -> Self {
        self.copy_retry = first;
        self
    }

    /// Sync drafts with the server every `pass`, once left alone `quiet`
    /// (tests; 10 s and 5 s otherwise).
    pub fn with_draft_pace(mut self, pass: Duration, quiet: Duration) -> Self {
        self.draft_pace = (pass, quiet);
        self
    }

    /// Where clients can reach this daemon.
    pub fn endpoint(&self) -> &Endpoint {
        &self.endpoint
    }

    /// The data directory this daemon owns.
    pub fn dirs(&self) -> &DataDirs {
        &self.dirs
    }

    /// Serve connections until `shutdown` completes or a client calls `daemon.shutdown`.
    pub async fn serve(self, shutdown: impl Future<Output = ()>) {
        let Self {
            mut listener,
            lock,
            endpoint,
            ui_token,
            store,
            vault,
            tls,
            oauth_apps,
            dirs,
            limits,
            late_send_grace,
            copy_retry,
            draft_pace,
        } = self;
        let (stop, mut stopped) = watch::channel(false);
        let feed = Arc::new(feed::Feed::new(*store.subscribe().borrow()));
        let agents_on = store
            .read(|conn| regards_store::settings::get(conn, agents::KEY))
            .await
            .map_or(true, |value| value.as_deref() != Some("off"));
        let state = Arc::new(State {
            agents: agents::Gate::new(agents_on),
            started: Instant::now(),
            stop,
            ui_token,
            dirs: dirs.clone(),
            store,
            vault: OnceCell::new_with(vault.map(Ok)),
            oauth: oauth::Oauth::new(oauth_apps),
            prefetch: prefetch::Prefetch::default(),
            contacts: contacts::Contacts::default(),
            tls,
            readers: reader::Readers::default(),
            sync: sync::Tracker::new(Arc::clone(&feed)),
            watchers: push::Watchers::default(),
            feed,
            blobs: Blobs::new(dirs.blobs()),
            attachments: attachments::Recent::default(),
            queue: queue::Queue::default(),
            backfills: backfill::Backfills::default(),
            outbox: sender::Outbox::default(),
            special: special::SpecialFolders::default(),
            scheduler: scheduler::Scheduler::default(),
            agent_limits: std::sync::Mutex::new(limits::Limits::new()),
            limits,
            late_send_grace,
            copy_retry,
            draft_pace,
        });
        let logging = state
            .store
            .read(|conn| regards_store::settings::get(conn, mail::CONNECTION_LOG))
            .await
            .is_ok_and(|value| value.as_deref() == Some("on"));
        if logging {
            mail::apply_connection_log(&state, true);
        }
        state.queue.attach(&state);
        queue::Queue::wake_all(&state);
        let follow = tokio::spawn({
            let state = Arc::clone(&state);
            async move { state.feed.follow(&state.store).await }
        });
        sync::spawn_all(Arc::clone(&state));
        let threading = tokio::spawn(mail::thread_backfill(Arc::clone(&state)));
        let sorting = tokio::spawn(smart::sort_stored(Arc::clone(&state)));
        let drafting = tokio::spawn(draft_sync::run(Arc::clone(&state)));
        let sending = tokio::spawn(sender::run(Arc::clone(&state)));
        let scheduling = tokio::spawn(scheduler::run(Arc::clone(&state)));
        let indexing = tokio::spawn(search::run(Arc::clone(&state)));
        let pruning = tokio::spawn(audit::prune(Arc::clone(&state)));
        let prefetching = tokio::spawn(prefetch::run(Arc::clone(&state)));
        let contacting = tokio::spawn(contacts::run(Arc::clone(&state)));
        let cleaning = tokio::spawn(cleanup::run(Arc::clone(&state)));
        tokio::task::spawn_blocking({
            let opened = state.dirs.opened();
            move || attachments::sweep(&opened)
        });
        tracing::info!(%endpoint, "daemon listening");

        tokio::pin!(shutdown);
        loop {
            tokio::select! {
                () = &mut shutdown => break,
                _ = stopped.changed() => break,
                accepted = listener.accept() => match accepted {
                    Ok(stream) => {
                        let state = Arc::clone(&state);
                        tokio::spawn(async move {
                            if let Err(error) = session::run(stream, state).await {
                                tracing::debug!(%error, "connection ended with an error");
                            }
                        });
                    }
                    Err(error) => {
                        tracing::warn!(%error, "failed to accept a connection");
                        tokio::time::sleep(Duration::from_millis(100)).await;
                    }
                },
            }
        }

        tracing::info!("daemon stopping");
        state.watchers.stop_all();
        state.backfills.stop_all();
        follow.abort();
        threading.abort();
        sorting.abort();
        drafting.abort();
        sending.abort();
        scheduling.abort();
        indexing.abort();
        pruning.abort();
        prefetching.abort();
        contacting.abort();
        cleaning.abort();
        drop(listener);
        // Releasing the lock last lets a replacement daemon start only after we stopped listening.
        drop(lock);
    }
}

/// Make the data directory private to its owner (`0700`) on Unix. On Windows,
/// the per-user application-data directory is already restricted to the user.
#[cfg(unix)]
fn restrict_to_owner(dir: &std::path::Path) -> io::Result<()> {
    use std::os::unix::fs::PermissionsExt;
    std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o700))
}

#[cfg(not(unix))]
fn restrict_to_owner(_dir: &std::path::Path) -> io::Result<()> {
    Ok(())
}

/// Debug builds only: also trust the CA certificates in this PEM file for IMAP,
/// to develop against a local test server. Release builds ignore it.
#[cfg(debug_assertions)]
const DEV_EXTRA_CA_ENV: &str = "REGARDS_DEV_EXTRA_CA";

fn default_tls() -> TlsOptions {
    #[cfg(debug_assertions)]
    if let Some(path) = std::env::var_os(DEV_EXTRA_CA_ENV) {
        match std::fs::read(&path).map_err(|e| e.to_string()).and_then(|pem| {
            TlsOptions::platform()
                .with_extra_roots_pem(&pem)
                .map_err(|e| e.to_string())
        }) {
            Ok(tls) => {
                tracing::warn!(path = %std::path::Path::new(&path).display(), "development build: trusting an extra IMAP CA");
                return tls;
            }
            Err(error) => tracing::error!(%error, "ignoring {DEV_EXTRA_CA_ENV}"),
        }
    }
    TlsOptions::platform()
}
