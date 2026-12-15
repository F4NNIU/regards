//! Per-user data locations.
//!
//! One daemon owns one data directory (ADR-0005). The default is a folder in
//! the platform's per-user local data directory, and a development (debug)
//! build has a folder of its own there, so it never opens, or migrates, the
//! installed app's data (#413). `REGARDS_DATA_DIR` overrides both, for tests
//! and throwaway instances.

use std::path::{Path, PathBuf};

/// Environment variable that overrides the data directory.
pub const DATA_DIR_ENV: &str = "REGARDS_DATA_DIR";

/// Directory name used inside the platform data directory.
const APP_DIR_NAME: &str = "Regards";

/// The same for a debug build: its own data, beside the installed app's.
const DEV_DIR_NAME: &str = "Regards-dev";

/// Locations used by one Regards instance.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DataDirs {
    data: PathBuf,
}

impl DataDirs {
    /// Resolve the data directory from `REGARDS_DATA_DIR` or the platform default:
    /// `%LOCALAPPDATA%\Regards` on Windows, `~/Library/Application Support/Regards`
    /// on macOS and `$XDG_DATA_HOME/Regards` (usually `~/.local/share/Regards`) on Linux.
    /// A debug build uses `Regards-dev` in the same place instead.
    pub fn resolve() -> Result<Self, PathError> {
        if let Some(dir) = std::env::var_os(DATA_DIR_ENV).filter(|v| !v.is_empty()) {
            return Ok(Self::at(dir));
        }
        let base = dirs::data_local_dir().ok_or(PathError::NoDataDir)?;
        Ok(Self::at(base.join(dir_name(cfg!(debug_assertions)))))
    }

    /// Use an explicit data directory.
    pub fn at(data: impl Into<PathBuf>) -> Self {
        Self { data: data.into() }
    }

    /// Root of the instance's data.
    pub fn data(&self) -> &Path {
        &self.data
    }

    /// File locked exclusively by the running daemon.
    pub fn lock_file(&self) -> PathBuf {
        self.data.join("daemon.lock")
    }

    /// Directory for runtime files such as the daemon socket on Unix.
    pub fn runtime(&self) -> PathBuf {
        self.data.join("run")
    }

    /// The main database (ADR-0008).
    pub fn mail_db(&self) -> PathBuf {
        self.data.join("mail.db")
    }

    /// The keyword index, which can be deleted and rebuilt (ADR-0008).
    pub fn search_db(&self) -> PathBuf {
        self.data.join("search.db")
    }

    /// Content-addressed files: downloaded messages (ADR-0008).
    pub fn blobs(&self) -> PathBuf {
        self.data.join("blobs")
    }

    /// Copies of attachments the person opened, for their programs to read.
    /// Emptied when the daemon starts.
    pub fn opened(&self) -> PathBuf {
        self.data.join("opened")
    }

    /// Copies of `mail.db` taken before each schema migration.
    pub fn backups(&self) -> PathBuf {
        self.data.join("backups")
    }

    /// Left by a daemon asked to remove everything: the next one to start
    /// removes what is left before opening anything.
    pub fn erase_marker(&self) -> PathBuf {
        self.data.join("erase-pending")
    }

    /// The desktop app's own settings, such as background mode.
    pub fn desktop_settings(&self) -> PathBuf {
        self.data.join("desktop.json")
    }

    /// Log of a daemon started in the background by a client. It never
    /// contains message content or secrets.
    pub fn daemon_log(&self) -> PathBuf {
        self.data.join("logs").join("daemon.log")
    }

    /// The desktop app's own log: what it could not do, and where it stopped
    /// if it ever does. Never message content, secrets or addresses.
    pub fn app_log(&self) -> PathBuf {
        self.data.join("logs").join("app.log")
    }

    /// The connection log, when the person turns it on (Settings › Support):
    /// commands and replies, never mail, passwords, tokens or addresses.
    pub fn connection_log(&self) -> PathBuf {
        self.data.join("logs").join("connections.log")
    }

    /// Whether `path` is a program the Windows installer put here: it
    /// installs into this same folder (`%LOCALAPPDATA%\Regards`). Nothing
    /// Regards keeps is an `.exe` at the top of its data, so removing the
    /// data leaves these alone.
    pub fn is_program(&self, path: &Path) -> bool {
        path.parent() == Some(self.data.as_path())
            && path
                .extension()
                .is_some_and(|extension| extension.eq_ignore_ascii_case("exe"))
    }

    /// Remove what Regards keeps here, all but `keep` and the programs
    /// ([`DataDirs::is_program`]). The number of entries that would not go.
    pub fn remove_kept(&self, keep: &[PathBuf]) -> usize {
        let Ok(entries) = std::fs::read_dir(&self.data) else {
            return 0;
        };
        let mut left = 0;
        for entry in entries.flatten() {
            let path = entry.path();
            if keep.contains(&path) || self.is_program(&path) {
                continue;
            }
            let removed = if path.is_dir() {
                std::fs::remove_dir_all(&path)
            } else {
                std::fs::remove_file(&path)
            };
            if removed.is_err() {
                left += 1;
            }
        }
        left
    }

    /// Short identifier derived from the data directory. It names per-instance
    /// resources such as the Windows named pipe; it is not a secret.
    pub fn scope_id(&self) -> String {
        let normalized = self.data.to_string_lossy().replace('\\', "/");
        #[cfg(any(windows, target_os = "macos"))]
        let normalized = normalized.to_lowercase();
        format!("{:016x}", fnv1a64(normalized.trim_end_matches('/').as_bytes()))
    }
}

/// Errors resolving data locations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PathError {
    /// The platform reports no per-user data directory.
    NoDataDir,
}

impl std::fmt::Display for PathError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::NoDataDir => write!(
                f,
                "no per-user data directory is available; set {DATA_DIR_ENV} to choose one"
            ),
        }
    }
}

impl std::error::Error for PathError {}

/// The data folder's name in the platform data directory: a debug build has
/// its own (as only a debug build reads `REGARDS_DEV_EXTRA_CA`).
fn dir_name(debug: bool) -> &'static str {
    if debug { DEV_DIR_NAME } else { APP_DIR_NAME }
}

/// 64-bit FNV-1a: small, stable across platforms and Rust versions.
fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn derived_paths_live_inside_the_data_dir() {
        let dirs = DataDirs::at("/tmp/regards-test");
        assert_eq!(dirs.lock_file(), Path::new("/tmp/regards-test/daemon.lock"));
        assert_eq!(dirs.runtime(), Path::new("/tmp/regards-test/run"));
    }

    #[test]
    fn a_debug_build_keeps_its_own_folder() {
        assert_eq!(dir_name(false), "Regards");
        assert_eq!(dir_name(true), "Regards-dev");
        // `cargo test` builds in debug: its default is the dev folder, never
        // the installed app's.
        if std::env::var_os(DATA_DIR_ENV).is_none()
            && let Ok(dirs) = DataDirs::resolve()
        {
            let expected = dir_name(cfg!(debug_assertions));
            assert_eq!(
                dirs.data().file_name(),
                Some(expected.as_ref()),
                "{}",
                dirs.data().display()
            );
        }
    }

    #[test]
    fn removing_the_data_leaves_the_installed_programs() {
        let temp = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(temp.path());
        for name in [
            "mail.db",
            "blobs/ab/cd",
            "blobs/tool.exe",
            "regards.exe",
            "Uninstall.EXE",
            "kept",
        ] {
            let path = temp.path().join(name);
            std::fs::create_dir_all(path.parent().unwrap()).unwrap();
            std::fs::write(path, b"x").unwrap();
        }
        assert_eq!(dirs.remove_kept(&[temp.path().join("kept")]), 0);
        let mut left: Vec<String> = std::fs::read_dir(temp.path())
            .unwrap()
            .flatten()
            .map(|entry| entry.file_name().to_string_lossy().into_owned())
            .collect();
        left.sort();
        assert_eq!(left, ["Uninstall.EXE", "kept", "regards.exe"]);
    }

    #[test]
    fn scope_id_is_stable_and_distinct() {
        let a = DataDirs::at("/tmp/a");
        let b = DataDirs::at("/tmp/b");
        assert_eq!(a.scope_id(), DataDirs::at("/tmp/a/").scope_id());
        assert_ne!(a.scope_id(), b.scope_id());
        assert_eq!(a.scope_id().len(), 16);
    }

    #[test]
    fn fnv_matches_reference_vector() {
        assert_eq!(fnv1a64(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(fnv1a64(b"a"), 0xaf63_dc4c_8601_ec8c);
    }
}
