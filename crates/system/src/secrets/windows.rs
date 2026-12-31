//! Windows' Credential Manager: entries of this user on this computer, which Windows encrypts for them. They do not go along to other
//! computers of a company's domain, as a sign-in is this computer's.

use std::{collections::HashMap, sync::Arc};

use futures_util::future::BoxFuture;
use keyring_core::{Entry, Error, api::CredentialStoreApi as _};
use secrecy::{SecretString, zeroize::Zeroizing};
use windows_native_keyring_store::Store;

use super::{
    SecretStore, SecretStoreError, blocking,
    line::{Left, Lines},
    parts::{self, Entries},
};

/// What the window of Credential Manager shows as the user's name is at most this long, in bytes of UTF-8 (`CRED_MAX_USERNAME_LENGTH`, which is
/// how the crate below counts it).
const LABEL_MAX: usize = 513;

pub(super) fn store() -> WindowsStore {
    WindowsStore(Lines::default())
}

/// The user's Credential Manager. A long secret is several entries, so the line of its key also keeps two changes of it apart.
pub(super) struct WindowsStore(Lines);

impl WindowsStore {
    fn ask<'a, T: Send + 'static>(
        &self,
        key: &str,
        left: Left,
        work: impl FnOnce(&Credentials, &str) -> Result<T, SecretStoreError> + Send + 'static,
    ) -> BoxFuture<'a, Result<T, SecretStoreError>> {
        let own = key.to_owned();
        self.0.ask(key, left, blocking(move || work(&Credentials(Store::new().map_err(told)?), &own)))
    }
}

impl SecretStore for WindowsStore {
    fn read<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<SecretString>, SecretStoreError>> {
        self.ask(key, Left::Dropped, |entries, key| parts::read(entries, key))
    }

    fn write<'a>(&'a self, key: &'a str, label: &'a str, value: &'a SecretString) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        let label = shown(label);
        let value = value.clone();
        self.ask(key, Left::Dropped, move |entries, key| parts::write(entries, key, &label, &value))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        self.ask(key, Left::Done, |entries, key| parts::delete(entries, key))
    }
}

/// `label` as the store takes it: plain, and cut between two characters.
fn shown(label: &str) -> String {
    let mut shown = String::new();
    for letter in label.chars().filter(|letter| !letter.is_control()) {
        if shown.len() + letter.len_utf8() > LABEL_MAX {
            break;
        }
        shown.push(letter);
    }
    shown
}

struct Credentials(Arc<Store>);

impl Credentials {
    fn entry(&self, name: &str) -> Result<Entry, SecretStoreError> {
        // With a name of its own the two others are not used.
        self.0.build("", "", Some(&HashMap::from([("target", name), ("persistence", "Local")]))).map_err(told)
    }
}

impl Entries for Credentials {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretStoreError> {
        match self.entry(name)?.get_secret() {
            Ok(content) => Ok(Some(Zeroizing::new(content))),
            Err(Error::NoEntry) => Ok(None),
            Err(error) => Err(told(error)),
        }
    }

    fn put(&self, name: &str, label: &str, content: &[u8]) -> Result<(), SecretStoreError> {
        let entry = self.entry(name)?;
        entry.set_secret(content).map_err(told)?;
        // The secret is stored by now, and the label only tells people whose it is.
        if let Err(error) = entry.update_attributes(&HashMap::from([("username", label)])) {
            tracing::debug!(error = %told(error), "an entry of the Credential Manager has no label");
        }
        Ok(())
    }

    fn remove(&self, name: &str) -> Result<(), SecretStoreError> {
        match self.entry(name)?.delete_credential() {
            Ok(()) | Err(Error::NoEntry) => Ok(()),
            Err(error) => Err(told(error)),
        }
    }
}

/// `BadEncoding` and `BadDataFormat` carry the secret, so only what Windows itself said is passed on.
#[allow(clippy::needless_pass_by_value, reason = "it is what `map_err` gives")]
fn told(error: Error) -> SecretStoreError {
    match error {
        // `ERROR_NO_SUCH_LOGON_SESSION`: a session over the network may have no store.
        Error::NoStorageAccess(_) => SecretStoreError::Unavailable,
        Error::PlatformFailure(error) => SecretStoreError::Other(error.to_string()),
        Error::TooLong(..) | Error::Invalid(..) => SecretStoreError::Other("Windows does not take this entry".to_owned()),
        _ => SecretStoreError::Other("Credential Manager gave an answer that is not understood".to_owned()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_label_is_cut_where_the_store_ends_it() {
        assert_eq!(shown("ann\n@example.org"), "ann@example.org");
        assert_eq!(shown(&"x".repeat(600)), "x".repeat(513));
        assert_eq!(shown(&"\u{1f600}".repeat(200)), "\u{1f600}".repeat(128));
    }

    #[test]
    fn errors_are_sorted_and_hold_no_secret() {
        assert_eq!(told(Error::NoStorageAccess("no session".into())), SecretStoreError::Unavailable);
        assert_eq!(told(Error::PlatformFailure("Windows error code 5".into())), SecretStoreError::Other("Windows error code 5".to_owned()));
        let secret = told(Error::BadEncoding(b"hunter2".to_vec()));
        assert!(!format!("{secret:?}").contains("104"), "{secret:?}");
    }
}
