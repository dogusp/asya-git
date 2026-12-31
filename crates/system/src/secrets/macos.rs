//! The Mac's login keychain. The newer one, the data protection keychain, takes only programs with a paid certificate.
//!
//! macOS gives an item to the program that made it, and knows a program without such a certificate by its very code. So after an update it
//! asks the user once whether the new version may read the item.

use std::{path::PathBuf, sync::Arc};

use core_foundation::data::CFData;
use futures_util::future::BoxFuture;
use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing};
use security_framework::{
    base::Error,
    item::{
        ItemAddOptions, ItemAddValue, ItemClass, ItemSearchOptions, ItemUpdateOptions, ItemUpdateValue, Location, SearchResult, update_item,
    },
    os::macos::keychain::SecKeychain,
};

use super::{
    SecretStore, SecretStoreError, blocking,
    line::{Left, Lines},
    text,
};

// `SecBase.h`.
const USER_CANCELED: i32 = -128;
const NOT_AVAILABLE: i32 = -25291;
const AUTH_FAILED: i32 = -25293;
const NO_SUCH_KEYCHAIN: i32 = -25294;
const ITEM_NOT_FOUND: i32 = -25300;
const NO_DEFAULT_KEYCHAIN: i32 = -25307;
const INTERACTION_NOT_ALLOWED: i32 = -25308;

pub(super) fn store() -> MacStore {
    MacStore::of(Keychain { file: None })
}

/// The user's keychain, behind the interface.
pub(super) struct MacStore {
    keychain: Arc<Keychain>,
    lines: Lines,
}

impl MacStore {
    fn of(keychain: Keychain) -> Self {
        Self { keychain: Arc::new(keychain), lines: Lines::default() }
    }

    fn ask<'a, T: Send + 'static>(
        &self,
        key: &str,
        left: Left,
        work: impl FnOnce(&Keychain, &str) -> Result<T, SecretStoreError> + Send + 'static,
    ) -> BoxFuture<'a, Result<T, SecretStoreError>> {
        let (keychain, own) = (Arc::clone(&self.keychain), key.to_owned());
        self.lines.ask(key, left, blocking(move || work(&keychain, &own)))
    }
}

impl SecretStore for MacStore {
    fn read<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<SecretString>, SecretStoreError>> {
        self.ask(key, Left::Dropped, Keychain::read)
    }

    fn write<'a>(&'a self, key: &'a str, label: &'a str, value: &'a SecretString) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        let (label, value) = (label.to_owned(), value.clone());
        self.ask(key, Left::Dropped, move |keychain, key| keychain.write(key, &label, &value))
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        self.ask(key, Left::Done, Keychain::delete)
    }
}

struct Keychain {
    /// One of a test's own; `None`: the user's.
    file: Option<PathBuf>,
}

impl Keychain {
    fn open(&self) -> Result<SecKeychain, SecretStoreError> {
        match &self.file {
            Some(file) => SecKeychain::open(file),
            None => SecKeychain::default(),
        }
        .map_err(told)
    }

    fn item(keychain: &SecKeychain, key: &str) -> ItemSearchOptions {
        let mut item = ItemSearchOptions::new();
        item.keychains(std::slice::from_ref(keychain)).class(ItemClass::generic_password()).service(crate::APP_ID).account(key);
        item
    }

    fn read(&self, key: &str) -> Result<Option<SecretString>, SecretStoreError> {
        let mut item = Self::item(&self.open()?, key);
        item.load_data(true).limit(1);
        match item.search() {
            Err(error) if error.code() == ITEM_NOT_FOUND => Ok(None),
            Err(error) => Err(told(error)),
            Ok(found) => match found.into_iter().next() {
                Some(SearchResult::Data(content)) => text(&Zeroizing::new(content)).map(Some),
                _ => Err(SecretStoreError::Other("the keychain gave an item without content".to_owned())),
            },
        }
    }

    fn write(&self, key: &str, label: &str, value: &SecretString) -> Result<(), SecretStoreError> {
        let keychain = self.open()?;
        let content = CFData::from_buffer(value.expose_secret().as_bytes());
        let mut change = ItemUpdateOptions::new();
        change.set_value(ItemUpdateValue::Data(content.clone())).set_label(label);
        // In one step, so that there is always one of the two.
        match update_item(&Self::item(&keychain, key), &change) {
            Err(error) if error.code() == ITEM_NOT_FOUND => {}
            done => return done.map_err(told),
        }
        let mut item = ItemAddOptions::new(ItemAddValue::Data { class: ItemClass::generic_password(), data: content });
        item.set_service(crate::APP_ID).set_account_name(key).set_label(label).set_location(Location::FileKeychain(keychain));
        item.add().map_err(told)
    }

    fn delete(&self, key: &str) -> Result<(), SecretStoreError> {
        match Self::item(&self.open()?, key).delete() {
            Err(error) if error.code() != ITEM_NOT_FOUND => Err(told(error)),
            _ => Ok(()),
        }
    }
}

fn told(error: Error) -> SecretStoreError {
    match error.code() {
        USER_CANCELED | AUTH_FAILED | INTERACTION_NOT_ALLOWED => SecretStoreError::Denied,
        NOT_AVAILABLE | NO_SUCH_KEYCHAIN | NO_DEFAULT_KEYCHAIN => SecretStoreError::Unavailable,
        code => SecretStoreError::Other(format!("macOS answered with error {code}")),
    }
}

#[cfg(test)]
mod tests {
    use security_framework::os::macos::keychain::CreateOptions;

    use super::*;

    /// A keychain of the test's own, never the user's.
    #[test]
    fn a_secret_is_kept_replaced_and_deleted() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("test.keychain");
        CreateOptions::new().password("made up").create(&file).unwrap();
        let store = Keychain { file: Some(file) };
        assert!(store.read("a").unwrap().is_none());
        for value in ["short".to_owned(), "ü".repeat(3000), "short again".to_owned()] {
            store.write("a", "Label", &SecretString::from(value.as_str())).unwrap();
            assert_eq!(store.read("a").unwrap().unwrap().expose_secret(), value);
        }
        assert!(store.read("b").unwrap().is_none());
        store.delete("a").unwrap();
        store.delete("a").unwrap();
        assert!(store.read("a").unwrap().is_none());
    }

    /// Through the interface, with callers that leave at once.
    #[tokio::test]
    async fn a_delete_nobody_waits_for_is_done() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("test.keychain");
        CreateOptions::new().password("made up").create(&file).unwrap();
        let store = MacStore::of(Keychain { file: Some(file) });
        store.write("a", "Label", &SecretString::from("one")).await.unwrap();
        drop(store.write("a", "Label", &SecretString::from("two")));
        drop(store.delete("a"));
        assert!(store.read("a").await.unwrap().is_none());
    }

    #[test]
    fn errors_are_sorted() {
        assert_eq!(told(Error::from_code(USER_CANCELED)), SecretStoreError::Denied);
        assert_eq!(told(Error::from_code(NO_DEFAULT_KEYCHAIN)), SecretStoreError::Unavailable);
        assert!(matches!(told(Error::from_code(-50)), SecretStoreError::Other(_)));
    }
}
