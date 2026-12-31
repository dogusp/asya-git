//! Linux: the freedesktop Secret Service (GNOME Keyring, KWallet, KeePassXC and others). In Flatpak the secret portal: it gives the app a key
//! that the host's store keeps, and the secrets are a file in the app's own folder that only this key opens. Where a sandbox has no such portal,
//! the Secret Service is asked there too.
//!
//! The attributes and the label of an item can be read by every program of the user, also while the keyring is locked. So the item is found by
//! a hash of the key.

use std::{collections::HashMap, sync::Arc};

use futures_util::future::{BoxFuture, FutureExt as _};
use oo7::{
    Keyring, Secret, XDG_SCHEMA_ATTRIBUTE,
    ashpd::{self, desktop::ResponseError},
    dbus::{Error as ServiceSide, ServiceError},
    file::Error as FileSide,
};
use secrecy::{ExposeSecret as _, SecretString};
use sha2::{Digest as _, Sha256};
use tokio::sync::Mutex;

use super::{
    SecretStore, SecretStoreError,
    line::{Left, Lines},
    text,
};
use crate::linux::is_absent;

pub(super) fn store() -> LinuxStore {
    LinuxStore::new(None)
}

/// The user's keyring, behind the interface.
#[derive(Debug)]
pub(super) struct LinuxStore {
    lines: Lines,
    kept: Arc<Kept>,
}

#[derive(Debug)]
struct Kept {
    /// A test's own bus; `None`: the user's.
    bus: Option<zbus::Connection>,
    /// Open since it was first needed.
    keyring: Mutex<Option<Arc<Keyring>>>,
}

impl LinuxStore {
    fn new(bus: Option<zbus::Connection>) -> Self {
        Self { lines: Lines::default(), kept: Arc::new(Kept { bus, keyring: Mutex::new(None) }) }
    }

    /// The Secret Service on a test's own bus.
    #[cfg(test)]
    fn on_connection(bus: zbus::Connection) -> Self {
        Self::new(Some(bus))
    }

    fn ask<'a>(&self, key: &str, left: Left, wish: Wish) -> BoxFuture<'a, Result<Option<Secret>, SecretStoreError>> {
        let (kept, attributes) = (Arc::clone(&self.kept), attributes(key));
        self.lines.ask(key, left, async move { kept.run(&attributes, &wish).await })
    }
}

impl Kept {
    /// The keyring, unlocked, and whether it was open before. One that is locked, or that has to be made first, asks the user.
    async fn unlocked(&self) -> Result<(Arc<Keyring>, bool), oo7::Error> {
        // Held while the user is asked, so that they are asked once.
        let mut known = self.keyring.lock().await;
        let was_known = known.is_some();
        let keyring = match &*known {
            Some(keyring) => Arc::clone(keyring),
            None => {
                let found = match &self.bus {
                    Some(bus) => Keyring::host_with_connection(bus.clone()).await?,
                    // Unchecked: when the host's store lost our key, what the old key closed is lost, and must not stand in the way of a new
                    // sign-in. Such items are simply not found.
                    None => Keyring::new_unchecked().await?,
                };
                Arc::clone(known.insert(Arc::new(found)))
            }
        };
        if let Err(error) = open(&keyring).await {
            *known = None;
            return Err(error);
        }
        Ok((keyring, was_known))
    }

    async fn run(&self, attributes: &HashMap<&'static str, String>, wish: &Wish) -> Result<Option<Secret>, SecretStoreError> {
        let mut is_second = false;
        loop {
            let (failure, was_known) = match self.unlocked().await {
                Ok((keyring, was_known)) => match wish.fulfil(&keyring, attributes).await {
                    Ok(done) => return Ok(done),
                    Err(error) => (told(&error), was_known),
                },
                Err(error) => (told(&error), false),
            };
            // What it knows may be out of date.
            *self.keyring.lock().await = None;
            // A keyring service that was started again knows our session no more. Every wish is one that can be fulfilled twice.
            if is_second || !was_known || failure == SecretStoreError::Denied {
                return Err(failure);
            }
            is_second = true;
        }
    }
}

async fn open(keyring: &Keyring) -> Result<(), oo7::Error> {
    if keyring.is_locked().await? {
        keyring.unlock().await?;
    }
    Ok(())
}

enum Wish {
    Read,
    Write { label: String, value: SecretString },
    Delete,
}

impl Wish {
    async fn fulfil(&self, keyring: &Keyring, attributes: &HashMap<&'static str, String>) -> Result<Option<Secret>, oo7::Error> {
        match self {
            Self::Read => match keyring.search_items(attributes).await?.first() {
                Some(item) => item.secret().await.map(Some),
                None => Ok(None),
            },
            Self::Write { label, value } => {
                keyring.create_item(label, attributes, Secret::text(value.expose_secret()), true).await.map(|()| None)
            }
            Self::Delete => keyring.delete(attributes).await.map(|()| None),
        }
    }
}

impl SecretStore for LinuxStore {
    fn read<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<SecretString>, SecretStoreError>> {
        let found = self.ask(key, Left::Dropped, Wish::Read);
        async move { found.await?.map(|secret| text(secret.as_bytes())).transpose() }.boxed()
    }

    fn write<'a>(&'a self, key: &'a str, label: &'a str, value: &'a SecretString) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        let written = self.ask(key, Left::Dropped, Wish::Write { label: label.to_owned(), value: value.clone() });
        async move { written.await.map(drop) }.boxed()
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        let deleted = self.ask(key, Left::Done, Wish::Delete);
        async move { deleted.await.map(drop) }.boxed()
    }
}

fn attributes(key: &str) -> HashMap<&'static str, String> {
    let hash = Sha256::digest(key.as_bytes());
    let hash = hash.iter().map(|byte| format!("{byte:02x}")).collect();
    HashMap::from([(XDG_SCHEMA_ATTRIBUTE, format!("{}.Token", crate::APP_ID)), ("application", crate::APP_ID.to_owned()), ("key", hash)])
}

/// Sorts oo7's errors by what the user can do.
fn told(error: &oo7::Error) -> SecretStoreError {
    let is_missing = match error {
        oo7::Error::DBus(ServiceSide::Dismissed | ServiceSide::Service(ServiceError::IsLocked(_))) => return SecretStoreError::Denied,
        oo7::Error::DBus(ServiceSide::ZBus(error) | ServiceSide::Service(ServiceError::ZBus(error))) => is_absent(error),
        oo7::Error::DBus(_) => false,
        oo7::Error::File(error) => match error.as_ref() {
            // GNOME's portal answers "other" when its window was closed, so both are the user's no.
            FileSide::Locked | FileSide::Portal(ashpd::Error::Response(ResponseError::Cancelled | ResponseError::Other)) => {
                return SecretStoreError::Denied;
            }
            FileSide::Portal(_) => true,
            _ => false,
        },
    };
    if is_missing {
        tracing::info!(%error, "there is no credential store");
        SecretStoreError::Unavailable
    } else {
        SecretStoreError::Other(error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::linux::test_bus::TestBus;

    /// The first token is short, the second longer than a line, the third not only ASCII.
    #[tokio::test]
    async fn a_secret_is_kept_replaced_and_deleted() {
        let bus = TestBus::with_keyring().await;
        let store = LinuxStore::on_connection(bus.connect().await);
        assert!(store.read("github.com/ann").await.unwrap().is_none());
        for value in ["short".to_owned(), "x".repeat(20_000), "tökən".to_owned()] {
            store.write("github.com/ann", "Asya for Git: Ann", &SecretString::from(value.as_str())).await.unwrap();
            assert_eq!(store.read("github.com/ann").await.unwrap().unwrap().expose_secret(), value);
        }
        assert!(store.read("github.com/ben").await.unwrap().is_none());
        store.delete("github.com/ann").await.unwrap();
        store.delete("github.com/ann").await.unwrap();
        assert!(store.read("github.com/ann").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn the_keyring_holds_one_item_that_names_no_account() {
        let bus = TestBus::with_keyring().await;
        let store = LinuxStore::on_connection(bus.connect().await);
        for value in ["one", "two"] {
            store.write("github.com/ann", "Label", &SecretString::from(value)).await.unwrap();
        }
        let keyring = Keyring::host_with_connection(bus.connect().await).await.unwrap();
        let items = keyring.search_items(&HashMap::from([("application", crate::APP_ID)])).await.unwrap();
        assert_eq!(items.len(), 1);
        let attributes = format!("{:?}", items[0].attributes().await.unwrap());
        assert!(!attributes.contains("ann") && !attributes.contains("github"), "{attributes}");
        assert_eq!(items[0].label().await.unwrap(), "Label");
    }

    #[tokio::test]
    async fn a_service_that_started_again_is_found_again() {
        let mut bus = TestBus::with_keyring().await;
        let store = LinuxStore::on_connection(bus.connect().await);
        store.write("a", "Label", &SecretString::from("one")).await.unwrap();
        bus.stop_services().await;
        assert_eq!(store.read("a").await.unwrap_err(), SecretStoreError::Unavailable);
        bus.start_keyring().await;
        assert_eq!(store.read("a").await.unwrap().unwrap().expose_secret(), "one");
        // And while the store still knows the old one.
        bus.stop_services().await;
        bus.start_keyring().await;
        assert_eq!(store.read("a").await.unwrap().unwrap().expose_secret(), "one");
    }

    /// The futures are dropped at once, as by a caller whose time is up.
    #[tokio::test]
    async fn a_delete_nobody_waits_for_is_done() {
        let bus = TestBus::with_keyring().await;
        let store = LinuxStore::on_connection(bus.connect().await);
        store.write("a", "Label", &SecretString::from("one")).await.unwrap();
        drop(store.write("a", "Label", &SecretString::from("two")));
        drop(store.delete("a"));
        assert!(store.read("a").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn without_a_service_there_is_no_store() {
        let bus = TestBus::start().await;
        let store = LinuxStore::on_connection(bus.connect().await);
        assert_eq!(store.read("a").await.unwrap_err(), SecretStoreError::Unavailable);
        assert_eq!(store.write("a", "Label", &SecretString::from("x")).await, Err(SecretStoreError::Unavailable));
        assert_eq!(store.delete("a").await, Err(SecretStoreError::Unavailable));
    }

    #[test]
    fn what_others_can_read_names_nobody() {
        let attributes = attributes("github.com/ann");
        assert!(!format!("{attributes:?}").contains("ann"));
        assert_eq!(attributes["key"].len(), 64);
        assert_ne!(attributes["key"], super::attributes("github.com/Ann")["key"]);
    }

    #[test]
    fn errors_are_sorted_by_what_the_user_can_do() {
        let service = |error| told(&oo7::Error::DBus(error));
        assert_eq!(service(ServiceSide::Dismissed), SecretStoreError::Denied);
        assert_eq!(service(ServiceSide::Service(ServiceError::IsLocked(String::new()))), SecretStoreError::Denied);
        assert_eq!(service(ServiceSide::ZBus(zbus::Error::Address("none".to_owned()))), SecretStoreError::Unavailable);
        assert!(matches!(service(ServiceSide::Deleted), SecretStoreError::Other(_)));
        let file = |error| told(&oo7::Error::from(error));
        assert_eq!(file(FileSide::Locked), SecretStoreError::Denied);
        assert_eq!(file(FileSide::Portal(ashpd::Error::Response(ResponseError::Other))), SecretStoreError::Denied);
        assert_eq!(file(FileSide::Portal(ashpd::Error::NoResponse)), SecretStoreError::Unavailable);
        assert!(matches!(file(FileSide::NoData), SecretStoreError::Other(_)));
    }
}
