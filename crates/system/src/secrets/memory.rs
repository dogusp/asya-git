//! A store that forgets everything with the program, for tests.

use std::{
    collections::BTreeMap,
    fmt,
    sync::{Mutex, MutexGuard, PoisonError},
};

use futures_util::future::{BoxFuture, FutureExt as _, ready};
use secrecy::SecretString;

use super::{SecretStore, SecretStoreError};

#[derive(Default)]
struct Kept {
    secrets: BTreeMap<String, (String, SecretString)>,
    failure: Option<SecretStoreError>,
    failed: usize,
}

/// A [`SecretStore`] in memory.
#[derive(Default)]
pub struct MemoryStore(Mutex<Kept>);

impl MemoryStore {
    /// An empty one.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Every call fails with `failure` from now on, or works again.
    pub fn set_failure(&self, failure: Option<SecretStoreError>) {
        self.kept().failure = failure;
    }

    /// So many calls failed. Each can have asked the user to unlock the store.
    #[must_use]
    pub fn failed(&self) -> usize {
        self.kept().failed
    }

    /// The keys that have a secret, in order.
    #[must_use]
    pub fn keys(&self) -> Vec<String> {
        self.kept().secrets.keys().cloned().collect()
    }

    /// The label of the secret under `key`.
    #[must_use]
    pub fn label(&self, key: &str) -> Option<String> {
        self.kept().secrets.get(key).map(|(label, _)| label.clone())
    }

    fn kept(&self) -> MutexGuard<'_, Kept> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn with<'a, T: Send + 'a>(&self, work: impl FnOnce(&mut Kept) -> T) -> BoxFuture<'a, Result<T, SecretStoreError>> {
        let mut kept = self.kept();
        let done = if let Some(failure) = kept.failure.clone() {
            kept.failed += 1;
            Err(failure)
        } else {
            Ok(work(&mut kept))
        };
        ready(done).boxed()
    }
}

impl fmt::Debug for MemoryStore {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MemoryStore").field("keys", &self.keys()).finish()
    }
}

impl SecretStore for MemoryStore {
    fn read<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<Option<SecretString>, SecretStoreError>> {
        self.with(|kept| kept.secrets.get(key).map(|(_, secret)| secret.clone()))
    }

    fn write<'a>(&'a self, key: &'a str, label: &'a str, value: &'a SecretString) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        self.with(|kept| {
            kept.secrets.insert(key.to_owned(), (label.to_owned(), value.clone()));
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> BoxFuture<'a, Result<(), SecretStoreError>> {
        self.with(|kept| {
            kept.secrets.remove(key);
        })
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use secrecy::ExposeSecret as _;

    use super::*;

    #[tokio::test]
    async fn it_keeps_replaces_and_forgets() {
        let store: Arc<dyn SecretStore> = Arc::new(MemoryStore::new());
        assert!(store.read("a").await.unwrap().is_none());
        for value in ["one", "two"] {
            store.write("a", "Label", &SecretString::from(value)).await.unwrap();
            assert_eq!(store.read("a").await.unwrap().unwrap().expose_secret(), value);
        }
        assert!(store.read("b").await.unwrap().is_none());
        store.delete("a").await.unwrap();
        store.delete("a").await.unwrap();
        assert!(store.read("a").await.unwrap().is_none());
    }

    #[tokio::test]
    async fn it_fails_when_told_and_loses_nothing() {
        let store = MemoryStore::new();
        store.write("a", "Label", &SecretString::from("one")).await.unwrap();
        store.set_failure(Some(SecretStoreError::Denied));
        assert_eq!(store.read("a").await.unwrap_err(), SecretStoreError::Denied);
        assert_eq!(store.write("a", "", &SecretString::from("two")).await, Err(SecretStoreError::Denied));
        assert_eq!(store.delete("a").await, Err(SecretStoreError::Denied));
        store.set_failure(None);
        assert_eq!(store.read("a").await.unwrap().unwrap().expose_secret(), "one");
        assert_eq!((store.keys(), store.label("a").as_deref()), (vec!["a".to_owned()], Some("Label")));
        assert!(!format!("{store:?}").contains("one"));
    }
}
