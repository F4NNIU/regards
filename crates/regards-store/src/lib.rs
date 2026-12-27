//! Local storage for one Regards data directory (ADR-0008).
//!
//! - **`mail.db`:** SQLite in WAL mode with foreign keys on, migrated to the
//!   latest schema when opened.
//! - **One writer:** a dedicated thread owns the only write connection and runs
//!   transactions one at a time. Each committed write increments the database
//!   `revision`, the change feed's cursor (ADR-0007).
//! - **Readers:** a small pool of read-only connections serves queries
//!   concurrently with the writer.
//! - **`search.db`:** the keyword index, attached to every connection as
//!   `search` ([`search`]). A broken one is replaced; if that fails too,
//!   mail works without search.
//!
//! The daemon is the only process that opens the database (ADR-0005).

pub mod access_requests;
pub mod accounts;
pub mod agent_sends;
pub mod arrivals;
pub mod audit;
pub mod blobs;
pub mod contacts;
pub mod draft_sync;
pub mod drafts;
pub mod holds;
pub mod identities;
pub mod images;
pub mod labels;
pub mod mailboxes;
pub mod marks;
pub mod messages;
mod migrate;
pub mod notes;
pub mod notices;
pub mod operations;
pub mod outbox;
pub mod people;
pub mod routes;
pub mod rules;
pub mod saved_searches;
pub mod search;
pub mod settings;
pub mod signatures;
pub mod smart;
pub mod templates;
pub mod threads;
pub mod undo;

use regards_core::paths::DataDirs;
use rusqlite::{Connection, OpenFlags, Transaction, TransactionBehavior};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, mpsc};
use std::time::Duration;
use tokio::sync::{Semaphore, oneshot, watch};

/// Read-only connections kept open.
const READERS: usize = 4;
/// How long a connection waits for a lock before failing.
const BUSY_TIMEOUT: Duration = Duration::from_secs(5);

/// Errors from the store.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("database migration failed: {0}")]
    Migration(#[from] rusqlite_migration::Error),
    #[error("the database was created by a newer version of Regards; update Regards to open it")]
    TooNew,
    #[error("could not access the data directory: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Conflict(String),
    #[error("stored data is invalid: {0}")]
    Corrupt(String),
    #[error("a database task failed unexpectedly")]
    Panicked,
    #[error("the store is closed")]
    Closed,
}

/// The value returned by a write transaction, and the revision it committed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Committed<T> {
    pub value: T,
    pub revision: i64,
}

type WriteJob = Box<dyn FnOnce(&mut Connection) + Send>;

/// How far a commit goes: `Quick` leaves the write-ahead log to the
/// operating system, `Durable` waits until it is on the disk.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Commit {
    Quick,
    Durable,
}

/// Handle to an open store. Cheap to clone.
#[derive(Clone)]
pub struct Store {
    inner: Arc<Inner>,
}

struct Inner {
    writer: mpsc::Sender<WriteJob>,
    readers: Mutex<Vec<Connection>>,
    read_permits: Arc<Semaphore>,
    /// The latest committed revision, for change notifications (ADR-0007).
    revisions: watch::Sender<i64>,
    /// Where the copies made before migrations are.
    backups: PathBuf,
}

impl Store {
    /// Open (creating if needed) and migrate the database of `dirs`.
    pub async fn open(dirs: &DataDirs) -> Result<Self, StoreError> {
        let dirs = dirs.clone();
        tokio::task::spawn_blocking(move || Self::open_blocking(&dirs.mail_db(), &dirs.search_db(), &dirs.backups()))
            .await
            .map_err(|_| StoreError::Panicked)?
    }

    fn open_blocking(path: &Path, search_db: &Path, backups: &Path) -> Result<Self, StoreError> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut writer = Connection::open(path)?;
        writer.busy_timeout(BUSY_TIMEOUT)?;
        writer.pragma_update(None, "journal_mode", "WAL")?;
        writer.pragma_update(None, "synchronous", "NORMAL")?;
        writer.pragma_update(None, "foreign_keys", true)?;
        migrate::to_latest(&mut writer, backups)?;
        let searching = open_search(&writer, search_db);
        // Both databases: what is deleted is overwritten, not left in free pages.
        writer.pragma_update(None, "secure_delete", true)?;

        let readers = (0..READERS)
            .map(|_| {
                let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
                conn.busy_timeout(BUSY_TIMEOUT)?;
                conn.pragma_update(None, "foreign_keys", true)?;
                if searching {
                    search::attach(&conn, search_db)?;
                }
                Ok(conn)
            })
            .collect::<Result<Vec<_>, StoreError>>()?;

        let revision: i64 = writer.query_row("SELECT value FROM revision", [], |row| row.get(0))?;
        let (sender, jobs) = mpsc::channel::<WriteJob>();
        std::thread::Builder::new()
            .name("regards-store-writer".into())
            .spawn(move || {
                let mut conn = writer;
                // Ends when every `Store` handle is dropped.
                for job in jobs {
                    job(&mut conn);
                }
            })?;

        Ok(Self {
            inner: Arc::new(Inner {
                writer: sender,
                readers: Mutex::new(readers),
                read_permits: Arc::new(Semaphore::new(READERS)),
                revisions: watch::Sender::new(revision),
                backups: backups.to_owned(),
            }),
        })
    }

    /// Run `f` in an immediate write transaction and commit it, incrementing the revision.
    /// If `f` fails, nothing is written.
    pub async fn write<T, F>(&self, f: F) -> Result<Committed<T>, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        self.write_with(Commit::Quick, f).await
    }

    async fn write_with<T, F>(&self, commit: Commit, f: F) -> Result<Committed<T>, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        let committed = self
            .run_write(commit, move |tx| {
                let value = f(tx)?;
                let revision = tx.query_row("UPDATE revision SET value = value + 1 RETURNING value", [], |row| {
                    row.get(0)
                })?;
                Ok(Committed { value, revision })
            })
            .await?;
        // Writes finish in order, but callers may resume out of order: keep the highest.
        self.inner.revisions.send_if_modified(|latest| {
            let newer = committed.revision > *latest;
            if newer {
                *latest = committed.revision;
            }
            newer
        });
        Ok(committed)
    }

    /// [`write`](Self::write), on the disk before it returns. Ordinary writes
    /// may be lost in a power cut, a moment of them, which is harmless: they
    /// are made again. A send that was claimed or taken back is not: without
    /// its record, the message would go out again, or after all (ADR-0010 §3).
    pub async fn write_durable<T, F>(&self, f: F) -> Result<Committed<T>, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        self.write_with(Commit::Durable, f).await
    }

    /// [`write`](Self::write) for what no client shows (the search index):
    /// committed without a new revision, so nobody is told to refetch.
    pub async fn write_quiet<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        self.run_write(Commit::Quick, f).await
    }

    /// Run `f` on the writer thread in an immediate transaction, committed if it succeeds.
    async fn run_write<T, F>(&self, commit: Commit, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Transaction<'_>) -> Result<T, StoreError> + Send + 'static,
    {
        let (done, result) = oneshot::channel();
        let job: WriteJob = Box::new(move |conn| {
            let outcome = catch_unwind(AssertUnwindSafe(|| {
                if commit == Commit::Durable {
                    conn.pragma_update(None, "synchronous", "FULL")?;
                }
                let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
                let value = f(&tx)?;
                tx.commit()?;
                Ok(value)
            }))
            .unwrap_or(Err(StoreError::Panicked));
            if commit == Commit::Durable {
                let _ = conn.pragma_update(None, "synchronous", "NORMAL");
            }
            let _ = done.send(outcome);
        });
        self.inner.writer.send(job).map_err(|_| StoreError::Closed)?;
        result.await.map_err(|_| StoreError::Closed)?
    }

    /// After an account was removed: what is left of it in the search index,
    /// in the write-ahead logs and in the backups goes too.
    pub async fn forget_removed(&self, account_id: &str) -> Result<(), StoreError> {
        while self.write_quiet(|tx| search::index(tx, 500)).await? > 0 {}
        let mut more = self.write_quiet(|tx| search::merge(tx, true)).await?;
        while more {
            more = self.write_quiet(|tx| search::merge(tx, false)).await?;
        }
        self.empty_logs().await?;
        let (backups, account_id) = (self.inner.backups.clone(), account_id.to_owned());
        tokio::task::spawn_blocking(move || migrate::forget_in_backups(&backups, &account_id))
            .await
            .map_err(|_| StoreError::Panicked)?
    }

    /// Move what the write-ahead logs hold into the databases and empty them.
    /// A log still being read is left for the next time.
    async fn empty_logs(&self) -> Result<(), StoreError> {
        let (done, result) = oneshot::channel();
        let job: WriteJob = Box::new(move |conn| {
            let outcome = conn.query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()));
            let _ = done.send(outcome);
        });
        self.inner.writer.send(job).map_err(|_| StoreError::Closed)?;
        Ok(result.await.map_err(|_| StoreError::Closed)??)
    }

    /// Follow the latest committed revision: the receiver wakes after each commit.
    pub fn subscribe(&self) -> watch::Receiver<i64> {
        self.inner.revisions.subscribe()
    }

    /// Run `f` on a read-only connection.
    pub async fn read<T, F>(&self, f: F) -> Result<T, StoreError>
    where
        T: Send + 'static,
        F: FnOnce(&Connection) -> Result<T, StoreError> + Send + 'static,
    {
        let permit = Arc::clone(&self.inner.read_permits)
            .acquire_owned()
            .await
            .map_err(|_| StoreError::Closed)?;
        let inner = Arc::clone(&self.inner);
        tokio::task::spawn_blocking(move || {
            let conn = inner
                .readers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .pop()
                .expect("a permit guarantees a free connection");
            let outcome = catch_unwind(AssertUnwindSafe(|| f(&conn))).unwrap_or(Err(StoreError::Panicked));
            inner
                .readers
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .push(conn);
            drop(permit);
            outcome
        })
        .await
        .map_err(|_| StoreError::Panicked)?
    }

    /// The revision of the latest committed write.
    pub async fn revision(&self) -> Result<i64, StoreError> {
        self.read(|conn| Ok(conn.query_row("SELECT value FROM revision", [], |row| row.get(0))?))
            .await
    }
}

/// Attach and prepare `search.db` on the writer; whether search is there.
/// The index can be rebuilt, so a broken one is deleted and made anew.
fn open_search(writer: &Connection, path: &Path) -> bool {
    let open = || -> Result<(), StoreError> {
        search::attach(writer, path)?;
        search::register_functions(writer)?;
        if let Err(error) = search::prepare(writer) {
            let _ = writer.execute_batch("DETACH DATABASE search");
            return Err(error);
        }
        Ok(())
    };
    let Err(error) = open() else { return true };
    tracing::warn!(%error, "the search index is unreadable: rebuilding it");
    for suffix in ["", "-wal", "-shm"] {
        let mut file = path.as_os_str().to_owned();
        file.push(suffix);
        let _ = std::fs::remove_file(file);
    }
    match open() {
        Ok(()) => true,
        Err(error) => {
            tracing::error!(%error, "search is not available");
            false
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn open_temp() -> (tempfile::TempDir, Store) {
        let temp = tempfile::tempdir().unwrap();
        let store = Store::open(&DataDirs::at(temp.path())).await.unwrap();
        (temp, store)
    }

    #[tokio::test]
    async fn opens_in_wal_mode_with_foreign_keys_and_fts5() {
        let (_temp, store) = open_temp().await;
        let (mode, fk, fts5) = store
            .read(|conn| {
                let mode: String = conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?;
                let fk: bool = conn.query_row("PRAGMA foreign_keys", [], |r| r.get(0))?;
                let fts5: bool = conn.query_row("SELECT sqlite_compileoption_used('ENABLE_FTS5')", [], |r| r.get(0))?;
                Ok((mode, fk, fts5))
            })
            .await
            .unwrap();
        assert_eq!(mode, "wal");
        assert!(fk);
        assert!(fts5, "search (ADR-0008 §4) needs FTS5 in the bundled SQLite");
    }

    #[tokio::test]
    async fn each_committed_write_increments_the_revision() {
        let (_temp, store) = open_temp().await;
        assert_eq!(store.revision().await.unwrap(), 0);
        let first = store.write(|_| Ok("a")).await.unwrap();
        let second = store.write(|_| Ok("b")).await.unwrap();
        assert_eq!((first.value, first.revision), ("a", 1));
        assert_eq!((second.value, second.revision), ("b", 2));
        assert_eq!(store.revision().await.unwrap(), 2);
    }

    #[tokio::test]
    async fn a_failed_or_panicking_write_changes_nothing_and_the_writer_survives() {
        let (_temp, store) = open_temp().await;
        let failed = store
            .write(|tx| {
                tx.execute("UPDATE revision SET value = 99", [])?;
                Err::<(), _>(StoreError::Conflict("no".into()))
            })
            .await;
        assert!(matches!(failed, Err(StoreError::Conflict(_))));

        let panicked = store
            .write(|_| -> Result<(), StoreError> { panic!("bug in a write") })
            .await;
        assert!(matches!(panicked, Err(StoreError::Panicked)));

        assert_eq!(store.revision().await.unwrap(), 0);
        assert_eq!(store.write(|_| Ok(())).await.unwrap().revision, 1);
    }

    #[tokio::test]
    async fn a_durable_write_waits_for_the_disk_and_the_next_one_does_not() {
        let (_temp, store) = open_temp().await;
        let level = |tx: &Transaction<'_>| Ok(tx.query_row("PRAGMA synchronous", [], |r| r.get::<_, i64>(0))?);
        assert_eq!(store.write(level).await.unwrap().value, 1, "NORMAL");
        assert_eq!(store.write_durable(level).await.unwrap().value, 2, "FULL");
        assert_eq!(store.write(level).await.unwrap().value, 1);
        // Also after one that failed.
        let _ = store
            .write_durable(|_| Err::<(), _>(StoreError::Conflict("no".into())))
            .await;
        assert_eq!(store.write(level).await.unwrap().value, 1);
    }

    #[tokio::test]
    async fn subscribers_see_each_new_revision() {
        let (_temp, store) = open_temp().await;
        let mut revisions = store.subscribe();
        assert_eq!(*revisions.borrow(), 0);
        store.write(|_| Ok(())).await.unwrap();
        revisions.changed().await.unwrap();
        assert_eq!(*revisions.borrow_and_update(), 1);
        // A failed write commits nothing and wakes nobody.
        let _ = store.write(|_| Err::<(), _>(StoreError::Conflict("no".into()))).await;
        assert!(!revisions.has_changed().unwrap());
    }

    #[tokio::test]
    async fn a_broken_search_index_is_made_anew() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(temp.path());
        std::fs::write(dirs.search_db(), b"not a database, not at all").unwrap();
        let store = Store::open(&dirs).await.unwrap();
        let version: i64 = store
            .read(|conn| Ok(conn.query_row("PRAGMA search.user_version", [], |r| r.get(0))?))
            .await
            .unwrap();
        assert!(version > 0);
        let failed = store
            .read(|conn| Ok(conn.execute("DELETE FROM search.texts", [])?))
            .await;
        assert!(failed.is_err(), "readers cannot write the index either");
    }

    #[tokio::test]
    async fn readers_cannot_write() {
        let (_temp, store) = open_temp().await;
        let result = store
            .read(|conn| Ok(conn.execute("UPDATE revision SET value = 5", [])?))
            .await;
        assert!(result.is_err());
    }

    #[tokio::test]
    async fn reopening_keeps_data_and_does_not_migrate_again() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(temp.path());
        let store = Store::open(&dirs).await.unwrap();
        store.write(|_| Ok(())).await.unwrap();
        drop(store);
        let store = Store::open(&dirs).await.unwrap();
        assert_eq!(store.revision().await.unwrap(), 1);
        assert!(!dirs.backups().exists(), "no migration ran, so no backup was taken");
    }
}
