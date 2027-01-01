//! Pictures of a diff on their way to Qt's image provider `changed` (`shims/pictures.cpp`). Each has a number, and is there as long as its view
//! shows it. QML asks by the numbers only.

use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex, PoisonError,
        atomic::{AtomicU64, Ordering},
    },
};

type Pictures = HashMap<u64, Arc<[u8]>>;

static PICTURES: Mutex<Option<Pictures>> = Mutex::new(None);
static LAST: AtomicU64 = AtomicU64::new(0);

fn with<R>(what: impl FnOnce(&mut Pictures) -> R) -> R {
    what(PICTURES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

/// A picture that is shown. It is forgotten with this.
#[derive(Debug)]
pub(crate) struct Held(u64);

impl Held {
    pub(crate) fn new(bytes: Vec<u8>) -> Self {
        let number = LAST.fetch_add(1, Ordering::Relaxed) + 1;
        with(|pictures| pictures.insert(number, bytes.into()));
        Self(number)
    }

    /// What the provider knows it by.
    pub(crate) fn name(&self) -> String {
        self.0.to_string()
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        with(|pictures| pictures.remove(&self.0));
    }
}

/// For the provider. None for one that is not shown any more.
pub(crate) fn bytes(name: &str) -> Option<Arc<[u8]>> {
    let number = name.parse().ok()?;
    with(|pictures| pictures.get(&number).cloned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_there_while_it_is_shown() {
        let held = Held::new(vec![1, 2]);
        let name = held.name();
        assert_eq!(bytes(&name).as_deref(), Some(&[1, 2][..]));
        drop(held);
        assert!(bytes(&name).is_none() && bytes("../1").is_none());
    }
}
