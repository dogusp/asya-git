//! The system's credential store: the only place where a token is kept.
//!
//! | System | File | Where |
//! | --- | --- | --- |
//! | Linux | `linux.rs` | the Secret Service; in Flatpak a keyring file that only the key from the secret portal opens |
//! | Windows | `windows.rs` | Credential Manager, for this computer only |
//! | macOS | `macos.rs` | the login keychain |
//!
//! Every call may bring up the system's own question ("unlock your keyring"), so it can take as long as the user does. Where there is no
//! store, [`SecretStoreError::Unavailable`] says so and nothing is written anywhere else.

use std::sync::Arc;

use futures_util::future::BoxFuture;
use secrecy::SecretString;

#[cfg(target_os = "linux")]
#[path = "secrets/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "secrets/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "secrets/windows.rs"]
mod here;

mod line;
#[cfg(any(test, feature = "test-support"))]
mod memory;
#[cfg(any(test, windows))]
mod parts;

#[cfg(any(test, feature = "test-support"))]
pub use memory::MemoryStore;

/// Why the store did not do it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SecretStoreError {
    /// This computer has none, or none that runs.
    #[error("this computer has no credential store that can be reached")]
    Unavailable,
    /// The user, or the system for them, said no: the store stayed locked.
    #[error("the credential store was not unlocked")]
    Denied,
    /// Anything else, in the system's words. Never holds a secret.
    #[error("the credential store failed: {0}")]
    Other(String),
}

/// A place for secrets, each under a key of the caller's.
///
/// A secret is replaced as a whole: whatever fails, the old one or the new one is there.
///
/// What is asked for about one key is done in the order of the calls, not of the waiting. Whoever stops waiting takes nothing back: a write that
/// has begun is finished, and a delete is always done, so a secret that was deleted last stays deleted. The calls are made inside of a Tokio
/// runtime.
pub trait SecretStore: Send + Sync {
    /// The secret under `key`; `None` when there is none.
    ///
    /// # Errors
    ///
    /// [`SecretStoreError`].
    fn read<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<SecretString>, SecretStoreError>>;

    /// Puts `value` under `key`, in place of what was there. `label` is what the system's own window shows beside it; other programs of the
    /// user can read it.
    ///
    /// # Errors
    ///
    /// [`SecretStoreError`].
    fn write<'a>(&'a self, key: &'a str, label: &'a str, value: &'a SecretString) -> BoxFuture<'a, Result<(), SecretStoreError>>;

    /// Removes what is under `key`. That there is nothing is no error.
    ///
    /// # Errors
    ///
    /// [`SecretStoreError`].
    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretStoreError>>;
}

/// The store of this system. Nothing is asked of it before the first call.
#[must_use]
pub fn system() -> Arc<dyn SecretStore> {
    Arc::new(here::store())
}

/// Does `work`, which waits for the system, on a thread that may wait.
#[cfg(not(target_os = "linux"))]
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> Result<T, SecretStoreError> + Send + 'static) -> Result<T, SecretStoreError> {
    tokio::task::spawn_blocking(work).await.unwrap_or_else(|_| Err(SecretStoreError::Other("the call to the system broke off".to_owned())))
}

/// The bytes of a stored secret as text.
fn text(bytes: &[u8]) -> Result<SecretString, SecretStoreError> {
    std::str::from_utf8(bytes).map(SecretString::from).map_err(|_| SecretStoreError::Other("what is stored there is not ours".to_owned()))
}

#[cfg(test)]
mod tests {
    use secrecy::ExposeSecret as _;

    use super::*;

    #[test]
    fn only_text_is_a_secret_of_ours() {
        assert_eq!(text("tökən".as_bytes()).unwrap().expose_secret(), "tökən");
        assert!(matches!(text(b"\xff"), Err(SecretStoreError::Other(_))));
    }

    #[test]
    fn no_error_holds_what_was_stored() {
        let error = text(b"hunter2\xff").unwrap_err();
        assert!(!format!("{error} {error:?}").contains("hunter2"));
    }
}
