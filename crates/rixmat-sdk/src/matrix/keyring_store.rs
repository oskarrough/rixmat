//! Where the saved session lives: the store passphrase and the OAuth or Matrix
//! tokens, as one JSON secret. The OS keyring by default (Secret Service on
//! Linux, Keychain on macOS), or Windows DPAPI on WSL. Plain files require
//! `RIXMAT_INSECURE_SESSION_FILE=1`, and never as a silent fallback.

use anyhow::{Context, Result};
use std::{
    error::Error as StdError,
    fmt, fs, io,
    path::{Path, PathBuf},
    sync::Arc,
};
use tempfile::NamedTempFile;

/// Opts into keeping secrets in a plain file, e.g. on a machine without a
/// keyring daemon. Off unless set to `1`.
pub(super) const INSECURE_FILE_ENV: &str = "RIXMAT_INSECURE_SESSION_FILE";
const SERVICE: &str = "rixmat";
const FILE: &str = "session.json";

/// One secret slot, for one data directory.
pub(super) trait SecretStore: Send + Sync {
    fn get(&self) -> Result<Option<String>>;
    fn set(&self, secret: &str) -> Result<()>;
    fn delete(&self) -> Result<()>;
}

pub(super) type Secrets = Arc<dyn SecretStore>;

#[cfg(target_os = "linux")]
mod wsl;

/// Explicit plain-file opt-in takes precedence over platform detection.
pub(super) fn open(dir: &Path) -> Result<Secrets> {
    if std::env::var_os(INSECURE_FILE_ENV).is_some_and(|v| v == "1") {
        tracing::warn!("{INSECURE_FILE_ENV}=1: keeping the session in a plain file");
        return Ok(Arc::new(FileStore::new(dir)));
    }
    #[cfg(target_os = "linux")]
    if wsl::detected() {
        return Ok(Arc::new(wsl::Dpapi(FileStore::new(dir))));
    }
    keyring(dir)
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn keyring(dir: &Path) -> Result<Secrets> {
    Ok(Arc::new(KeyringStore::new(dir)?))
}

#[cfg(not(any(target_os = "linux", target_os = "macos")))]
fn keyring(_dir: &Path) -> Result<Secrets> {
    anyhow::bail!(
        "No system keyring on this platform; set {INSECURE_FILE_ENV}=1 to keep the session in a plain file"
    )
}

/// The OS keyring, one entry per data directory so two accounts can run at
/// once. A `session.json` left by an older build moves into it on first read.
#[cfg(any(target_os = "linux", target_os = "macos"))]
pub(super) struct KeyringStore {
    entry: keyring::Entry,
    legacy: FileStore,
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl KeyringStore {
    pub fn new(dir: &Path) -> Result<Self> {
        let account = dir.to_string_lossy();
        Ok(Self {
            entry: keyring::Entry::new(SERVICE, &account).map_err(unavailable)?,
            legacy: FileStore::new(dir),
        })
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
impl SecretStore for KeyringStore {
    fn get(&self) -> Result<Option<String>> {
        match self.entry.get_password() {
            Ok(secret) => Ok(Some(secret)),
            Err(keyring::Error::NoEntry) => {
                let Some(secret) = self.legacy.get()? else {
                    return Ok(None);
                };
                self.set(&secret)?;
                self.legacy.delete()?;
                Ok(Some(secret))
            }
            Err(e) => Err(unavailable(e)),
        }
    }
    fn set(&self, secret: &str) -> Result<()> {
        self.entry.set_password(secret).map_err(unavailable)
    }
    fn delete(&self) -> Result<()> {
        match self.entry.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => (),
            Err(e) => return Err(unavailable(e)),
        }
        self.legacy.delete()
    }
}

/// Why the system keyring could not be used, for the sign-in card.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum KeyringProblem {
    /// No keyring daemon is running at all.
    NoDaemon,
    /// A keyring exists, but is locked or otherwise failing.
    LockedOrFailed,
}

impl KeyringProblem {
    /// The calm, cause-free text the user sees.
    pub(super) fn text(self) -> &'static str {
        match self {
            Self::NoDaemon => concat!(
                "Sessions can't be saved because no system keyring is running. ",
                "Start GNOME Keyring or KWallet, or set RIXMAT_INSECURE_SESSION_FILE=1 ",
                "to keep the session in a plain file."
            ),
            Self::LockedOrFailed => concat!(
                "System keyring unavailable. Start or unlock GNOME Keyring, KWallet or Keychain, ",
                "or set RIXMAT_INSECURE_SESSION_FILE=1 to keep the session in a plain file."
            ),
        }
    }
}

/// A keyring failure that survives in an error chain so the UI can map it
/// without showing the raw platform causes.
#[derive(Debug)]
pub(super) struct KeyringUnavailable {
    problem: KeyringProblem,
    cause: Box<dyn StdError + Send + Sync>,
}

impl KeyringUnavailable {
    pub(super) fn new(problem: KeyringProblem, cause: Box<dyn StdError + Send + Sync>) -> Self {
        Self { problem, cause }
    }
    pub(super) fn problem(&self) -> KeyringProblem {
        self.problem
    }
}

impl fmt::Display for KeyringUnavailable {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.problem.text())
    }
}

impl StdError for KeyringUnavailable {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        Some(self.cause.as_ref())
    }
}

/// No daemon means no Secret Service name on the session bus (or no bus at all).
/// A locked keyring or a failed call keeps the other variant, so it stays an error.
fn classify(chain: &str) -> KeyringProblem {
    let lower = chain.to_ascii_lowercase();
    if [
        "org.freedesktop.dbus.error.serviceunknown",
        "org.freedesktop.dbus.error.namehasnoowner",
        "the name is not activatable",
        "not provided by any .service files",
        "no secret service provider or dbus session found",
    ]
    .iter()
    .any(|marker| lower.contains(marker))
    {
        KeyringProblem::NoDaemon
    } else {
        KeyringProblem::LockedOrFailed
    }
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn cause_chain(error: &dyn StdError) -> String {
    let mut text = error.to_string();
    let mut source = error.source();
    while let Some(cause) = source {
        text.push_str(": ");
        text.push_str(&cause.to_string());
        source = cause.source();
    }
    text
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
fn unavailable(e: keyring::Error) -> anyhow::Error {
    let chain = cause_chain(&e);
    let problem = classify(&chain);
    let msg = match problem {
        KeyringProblem::NoDaemon => "no system keyring daemon",
        KeyringProblem::LockedOrFailed => "system keyring unavailable",
    };
    tracing::warn!(cat = "matrix", op = "keyring", msg, error = %chain);
    anyhow::Error::new(KeyringUnavailable::new(problem, Box::new(e)))
}

/// A private file in the data directory, replaced atomically.
pub(super) struct FileStore {
    path: PathBuf,
}

impl FileStore {
    pub fn new(dir: &Path) -> Self {
        Self { path: dir.join(FILE) }
    }
}

impl SecretStore for FileStore {
    fn get(&self) -> Result<Option<String>> {
        match fs::read_to_string(&self.path) {
            Ok(s) => Ok(Some(s)),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e).context("Cannot read session file"),
        }
    }
    fn set(&self, secret: &str) -> Result<()> {
        let dir = self.path.parent().context("Session file has no directory")?;
        let mut file = NamedTempFile::new_in(dir)?;
        io::Write::write_all(&mut file, secret.as_bytes())?;
        file.as_file().sync_all()?;
        file.persist(&self.path)?;
        Ok(())
    }
    fn delete(&self) -> Result<()> {
        match fs::remove_file(&self.path) {
            Err(e) if e.kind() != io::ErrorKind::NotFound => Err(e.into()),
            _ => Ok(()),
        }
    }
}

/// Holds the secret in memory, for tests and headless runs.
#[cfg(test)]
#[derive(Default)]
pub(super) struct MemoryStore(std::sync::Mutex<Option<String>>);

#[cfg(test)]
impl SecretStore for MemoryStore {
    fn get(&self) -> Result<Option<String>> {
        Ok(self.0.lock().unwrap().clone())
    }
    fn set(&self, secret: &str) -> Result<()> {
        *self.0.lock().unwrap() = Some(secret.to_owned());
        Ok(())
    }
    fn delete(&self) -> Result<()> {
        *self.0.lock().unwrap() = None;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn file_store_is_private_and_atomic() {
        let temp = tempfile::tempdir().unwrap();
        let store = FileStore::new(temp.path());
        assert!(store.get().unwrap().is_none());
        store.set("one").unwrap();
        store.set("two").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("two"));
        let mode = fs::metadata(temp.path().join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        store.delete().unwrap();
        store.delete().unwrap();
        assert!(store.get().unwrap().is_none());
    }

    #[test]
    fn memory_store_roundtrip() {
        let store = MemoryStore::default();
        store.set("secret").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("secret"));
        store.delete().unwrap();
        assert!(store.get().unwrap().is_none());
    }

    /// Talks to the real keyring; run with `--ignored` on a desktop session.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[test]
    #[ignore = "needs a running keyring daemon"]
    fn keyring_roundtrip_and_migration() {
        let temp = tempfile::tempdir().unwrap();
        FileStore::new(temp.path()).set("legacy").unwrap();
        let store = KeyringStore::new(temp.path()).unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("legacy"));
        assert!(!temp.path().join(FILE).exists());
        store.set("fresh").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("fresh"));
        store.delete().unwrap();
        assert!(store.get().unwrap().is_none());
    }

    #[test]
    fn keyring_messages_hide_the_platform_chain() {
        let wsl = "Platform secure storage failure: zbus error: \
                   org.freedesktop.DBus.Error.ServiceUnknown: The name is not activatable";
        assert_eq!(classify(wsl), KeyringProblem::NoDaemon);
        let locked = "Couldn't access platform secure storage: SS Error: object locked";
        assert_eq!(classify(locked), KeyringProblem::LockedOrFailed);
        for problem in [KeyringProblem::NoDaemon, KeyringProblem::LockedOrFailed] {
            let text = problem.text();
            assert!(!text.to_ascii_lowercase().contains("zbus"));
            assert!(!text.to_ascii_lowercase().contains("dbus"));
            assert!(text.contains("RIXMAT_INSECURE_SESSION_FILE=1"));
        }
        let notice = KeyringProblem::NoDaemon.text();
        assert!(notice.contains("no system keyring is running"));
        assert!(notice.contains("Start GNOME Keyring or KWallet"));
    }

    /// The backend calls the keyring from its single-threaded runtime.
    #[cfg(any(target_os = "linux", target_os = "macos"))]
    #[tokio::test]
    #[ignore = "needs a running keyring daemon"]
    async fn keyring_works_inside_the_backend_runtime() {
        let temp = tempfile::tempdir().unwrap();
        let store = KeyringStore::new(temp.path()).unwrap();
        store.set("inside").unwrap();
        assert_eq!(store.get().unwrap().as_deref(), Some("inside"));
        store.delete().unwrap();
    }
}
