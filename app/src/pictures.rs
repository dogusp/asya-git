//! Pictures of people as the services gave them, for the image provider `avatar`. They come from the core alone; nothing here fetches one, and no
//! name or address of a person is in what QML asks for, only a number.

use std::{
    collections::{HashMap, VecDeque},
    sync::{Arc, Mutex, PoisonError},
};

/// How many bytes of pictures are kept, as they came.
const LIMIT: usize = 16 * 1024 * 1024;

#[derive(Default)]
struct Pictures {
    /// The number of a person's picture.
    numbers: HashMap<String, u64>,
    bytes: HashMap<u64, Arc<[u8]>>,
    /// Oldest first.
    order: VecDeque<(String, u64)>,
    size: usize,
    last: u64,
}

static PICTURES: Mutex<Option<Pictures>> = Mutex::new(None);

fn with<R>(what: impl FnOnce(&mut Pictures) -> R) -> R {
    what(PICTURES.lock().unwrap_or_else(PoisonError::into_inner).get_or_insert_default())
}

/// Keeps the picture of `person` (whatever the core knows them by) and gives what `Avatar.picture` is set to. A new picture has a new name, as Qt
/// remembers what it drew for one.
#[must_use]
pub fn give(person: &str, bytes: &[u8]) -> String {
    with(|pictures| pictures.give(person, bytes, LIMIT)).to_string()
}

/// What `Avatar.picture` is set to for `person`; empty without a picture, which shows the initials.
#[must_use]
pub fn of(person: &str) -> String {
    with(|pictures| pictures.numbers.get(person).map(ToString::to_string)).unwrap_or_default()
}

/// Forgets the picture of `person`: they signed out.
pub fn forget(person: &str) {
    with(|pictures| pictures.forget(person));
}

/// The bytes behind a name, for the provider.
pub(crate) fn bytes(name: &str) -> Option<Arc<[u8]>> {
    with(|pictures| pictures.bytes.get(&name.parse().ok()?).cloned())
}

impl Pictures {
    fn give(&mut self, person: &str, bytes: &[u8], limit: usize) -> u64 {
        if let Some(number) = self.numbers.get(person)
            && self.bytes.get(number).is_some_and(|known| **known == *bytes)
        {
            return *number;
        }
        self.forget(person);
        self.last += 1;
        self.size += bytes.len();
        self.numbers.insert(person.to_owned(), self.last);
        self.bytes.insert(self.last, bytes.into());
        self.order.push_back((person.to_owned(), self.last));
        while self.size > limit && self.order.len() > 1 {
            if let Some((oldest, _)) = self.order.front().cloned() {
                self.forget(&oldest);
            }
        }
        self.last
    }

    fn forget(&mut self, person: &str) {
        if let Some(number) = self.numbers.remove(person) {
            self.size -= self.bytes.remove(&number).map_or(0, |bytes| bytes.len());
            self.order.retain(|(_, one)| *one != number);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_picture_has_a_new_name() {
        let mut pictures = Pictures::default();
        let first = pictures.give("ada", b"one", 100);
        assert_eq!(pictures.give("ada", b"one", 100), first);
        let second = pictures.give("ada", b"two", 100);
        assert_ne!(first, second);
        assert!(!pictures.bytes.contains_key(&first));
        assert_eq!(&*pictures.bytes[&second], b"two");
    }

    #[test]
    fn the_oldest_go_when_there_are_too_many() {
        let mut pictures = Pictures::default();
        for person in ["a", "b", "c"] {
            pictures.give(person, b"1234", 8);
        }
        assert!(!pictures.numbers.contains_key("a") && pictures.numbers.len() == 2);
        assert_eq!(pictures.size, 8);
        pictures.forget("b");
        assert_eq!((pictures.size, pictures.order.len(), pictures.bytes.len()), (4, 1, 1));
    }

    #[test]
    fn who_has_none_has_an_empty_name() {
        assert_eq!(of("nobody-in-this-test"), "");
        let name = give("somebody-in-this-test", b"x");
        assert_eq!(of("somebody-in-this-test"), name);
        assert_eq!(bytes(&name).as_deref(), Some(&b"x"[..]));
        forget("somebody-in-this-test");
        assert!(bytes(&name).is_none() && bytes("../x").is_none());
    }
}
