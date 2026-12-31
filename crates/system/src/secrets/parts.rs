//! One secret in several entries, for a store that takes only short ones (Windows: 2,560 bytes).
//!
//! A key has a **head**. It holds the secret itself if that fits, and otherwise says in which of two sets, `a` or `b`, the parts are. A new
//! secret goes into the set that is not in use, then the head is replaced, which is one step, and then the old set is emptied. So wherever
//! this stops, the head leads to one whole secret, the old or the new.

use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing};

use super::{SecretStoreError, text};

/// The longest entry Windows takes, in bytes (`CRED_MAX_CREDENTIAL_BLOB_SIZE`).
pub(super) const ENTRY_MAX: usize = 2560;
/// How many parts there may be: 40 KB, far more than any token.
const PARTS_MAX: usize = 16;
/// The first byte of a head that has the secret after it.
const WHOLE: u8 = b'1';
/// The first byte of a head that leads to parts.
const PARTS: u8 = b'2';

/// The store's entries, each written, read or deleted in one step.
pub(super) trait Entries {
    fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretStoreError>;
    fn put(&self, name: &str, label: &str, content: &[u8]) -> Result<(), SecretStoreError>;
    /// Deletes one; that it is not there is no error.
    fn remove(&self, name: &str) -> Result<(), SecretStoreError>;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Set {
    A,
    B,
}

impl Set {
    fn other(self) -> Self {
        match self {
            Self::A => Self::B,
            Self::B => Self::A,
        }
    }

    fn letter(self) -> char {
        match self {
            Self::A => 'a',
            Self::B => 'b',
        }
    }
}

/// The name of the head of `key`. Windows takes `A` and `a` for the same, which are two keys to us, so capitals are written as numbers, and
/// so is everything that could be taken for something else.
fn head(key: &str) -> String {
    use std::fmt::Write as _;
    let mut name = format!("{}/", crate::APP_ID);
    for byte in key.bytes() {
        if byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-._/:@".contains(&byte) {
            name.push(char::from(byte));
        } else {
            // Writing to a string does not fail.
            let _ = write!(name, "%{byte:02x}");
        }
    }
    name
}

/// `#` is in no head.
fn part(key: &str, set: Set, number: usize) -> String {
    format!("{}#{}{number}", head(key), set.letter())
}

/// Where the parts are: the set, how many, and how long they are together.
fn leads(content: &[u8]) -> Option<(Set, usize, usize)> {
    let (&PARTS, rest) = content.split_first()? else { return None };
    let mut words = std::str::from_utf8(rest).ok()?.split(' ');
    let set = match words.next()? {
        "a" => Set::A,
        "b" => Set::B,
        _ => return None,
    };
    let count = words.next()?.parse().ok().filter(|&count| count <= PARTS_MAX)?;
    let length = words.next()?.parse().ok().filter(|&length| length <= PARTS_MAX * ENTRY_MAX)?;
    words.next().is_none().then_some((set, count, length))
}

fn damaged() -> SecretStoreError {
    SecretStoreError::Other("what is stored there is damaged".to_owned())
}

pub(super) fn read(entries: &impl Entries, key: &str) -> Result<Option<SecretString>, SecretStoreError> {
    let Some(content) = entries.get(&head(key))? else {
        return Ok(None);
    };
    if let Some((&WHOLE, secret)) = content.split_first() {
        return text(secret).map(Some);
    }
    let (set, count, length) = leads(&content).ok_or_else(damaged)?;
    let mut secret = Zeroizing::new(Vec::with_capacity(length));
    for number in 0..count {
        let part = entries.get(&part(key, set, number))?.ok_or_else(damaged)?;
        // Within the room that is there: a buffer that grows would leave its old one behind.
        if part.len() > length - secret.len() {
            return Err(damaged());
        }
        secret.extend_from_slice(&part);
    }
    if secret.len() == length { text(&secret).map(Some) } else { Err(damaged()) }
}

pub(super) fn write(entries: &impl Entries, key: &str, label: &str, secret: &SecretString) -> Result<(), SecretStoreError> {
    let secret = secret.expose_secret().as_bytes();
    if secret.len() > PARTS_MAX * ENTRY_MAX {
        return Err(SecretStoreError::Other("the secret is too long".to_owned()));
    }
    let head = head(key);
    let in_use = entries.get(&head)?.and_then(|content| leads(&content)).map(|(set, ..)| set);
    if secret.len() < ENTRY_MAX {
        let mut whole = Zeroizing::new(Vec::with_capacity(secret.len() + 1));
        whole.push(WHOLE);
        whole.extend_from_slice(secret);
        entries.put(&head, label, &whole)?;
        tidy(entries, key, &[Set::A, Set::B]);
        return Ok(());
    }
    let set = in_use.map_or(Set::A, Set::other);
    let parts = secret.chunks(ENTRY_MAX);
    let count = parts.len();
    for (number, content) in parts.enumerate() {
        entries.put(&part(key, set, number), label, content)?;
    }
    let leads = format!("{}{} {count} {}", char::from(PARTS), set.letter(), secret.len());
    entries.put(&head, label, leads.as_bytes())?;
    tidy(entries, key, &[set.other()]);
    Ok(())
}

pub(super) fn delete(entries: &impl Entries, key: &str) -> Result<(), SecretStoreError> {
    entries.remove(&head(key))?;
    for set in [Set::A, Set::B] {
        for number in 0..PARTS_MAX {
            entries.remove(&part(key, set, number))?;
        }
    }
    Ok(())
}

/// Deletes the parts that nothing leads to any more. The secret itself is stored by now, so a failure is no failure of the writing; the next
/// one tidies again.
fn tidy(entries: &impl Entries, key: &str, sets: &[Set]) {
    for &set in sets {
        for number in 0..PARTS_MAX {
            if let Err(error) = entries.remove(&part(key, set, number)) {
                tracing::debug!(%error, "a part of an old secret is still there");
                return;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::RefCell, collections::BTreeMap};

    use proptest::prelude::*;

    use super::*;

    /// As Windows' store: names in either case, short entries, and a call that can fail.
    #[derive(Default)]
    struct Short {
        entries: RefCell<BTreeMap<String, Vec<u8>>>,
        /// How many more changes succeed.
        changes_left: RefCell<Option<usize>>,
    }

    impl Short {
        fn change(&self) -> Result<(), SecretStoreError> {
            match &mut *self.changes_left.borrow_mut() {
                Some(0) => Err(SecretStoreError::Other("cut off".to_owned())),
                Some(left) => {
                    *left -= 1;
                    Ok(())
                }
                None => Ok(()),
            }
        }

        fn stored(&self, key: &str) -> Option<String> {
            read(self, key).unwrap().map(|secret| secret.expose_secret().to_owned())
        }
    }

    impl Entries for Short {
        fn get(&self, name: &str) -> Result<Option<Zeroizing<Vec<u8>>>, SecretStoreError> {
            Ok(self.entries.borrow().get(&name.to_lowercase()).cloned().map(Zeroizing::new))
        }

        fn put(&self, name: &str, _: &str, content: &[u8]) -> Result<(), SecretStoreError> {
            assert!(content.len() <= ENTRY_MAX);
            self.change()?;
            self.entries.borrow_mut().insert(name.to_lowercase(), content.to_vec());
            Ok(())
        }

        fn remove(&self, name: &str) -> Result<(), SecretStoreError> {
            self.change()?;
            self.entries.borrow_mut().remove(&name.to_lowercase());
            Ok(())
        }
    }

    fn secret(length: usize, letter: &str) -> SecretString {
        SecretString::from(letter.repeat(length))
    }

    #[test]
    fn every_length_comes_back_and_nothing_is_left_over() {
        let store = Short::default();
        assert_eq!(store.stored("k"), None);
        for length in [0, 1, ENTRY_MAX - 1, ENTRY_MAX, ENTRY_MAX + 1, 3 * ENTRY_MAX, PARTS_MAX * ENTRY_MAX, 5] {
            write(&store, "k", "l", &secret(length, "x")).unwrap();
            assert_eq!(store.stored("k").unwrap().len(), length);
            let parts = if length < ENTRY_MAX { 0 } else { length.div_ceil(ENTRY_MAX) };
            assert_eq!(store.entries.borrow().len(), 1 + parts, "{length}");
        }
        write(&store, "k", "l", &secret(2 * ENTRY_MAX, "x")).unwrap();
        delete(&store, "k").unwrap();
        delete(&store, "k").unwrap();
        assert!(store.entries.borrow().is_empty());
    }

    #[test]
    fn letters_split_between_parts_come_back() {
        let store = Short::default();
        let text = format!("a{}", "ü".repeat(ENTRY_MAX));
        write(&store, "k", "l", &SecretString::from(text.as_str())).unwrap();
        assert_eq!(store.stored("k").unwrap(), text);
    }

    #[test]
    fn what_is_too_long_is_refused_and_the_old_stays() {
        let store = Short::default();
        write(&store, "k", "l", &secret(3, "x")).unwrap();
        assert!(write(&store, "k", "l", &secret(PARTS_MAX * ENTRY_MAX + 1, "x")).is_err());
        assert_eq!(store.stored("k").unwrap(), "xxx");
    }

    /// Cut off after every single step, between each kind of old secret and each kind of new one.
    #[test]
    fn wherever_a_change_stops_one_whole_secret_is_there() {
        let lengths = [3, 2 * ENTRY_MAX, 4 * ENTRY_MAX];
        for old in lengths {
            for new in lengths {
                for steps in 0..80 {
                    let store = Short::default();
                    write(&store, "k", "l", &secret(old, "o")).unwrap();
                    *store.changes_left.borrow_mut() = Some(steps);
                    let done = write(&store, "k", "l", &secret(new, "n")).is_ok();
                    *store.changes_left.borrow_mut() = None;
                    let there = store.stored("k").unwrap();
                    let expected = if done { "n".repeat(new) } else { "o".repeat(old) };
                    assert!(there == expected, "{old} -> {new}, {steps} steps");
                    // The next one works and tidies.
                    write(&store, "k", "l", &secret(old, "x")).unwrap();
                    write(&store, "k", "l", &secret(1, "x")).unwrap();
                    assert_eq!(store.entries.borrow().len(), 1);
                }
            }
        }
    }

    #[test]
    fn damage_is_told_and_can_be_written_over() {
        let store = Short::default();
        for content in ["", "3x", "2", "2c 1 5", "2a 99 5", "2a 1 999999999", "2a 1 5 7", "2a x 5", "2a 1 5"] {
            store.entries.borrow_mut().insert(head("k"), content.as_bytes().to_vec());
            assert!(read(&store, "k").is_err(), "{content}");
            write(&store, "k", "l", &secret(4, "x")).unwrap();
            assert_eq!(store.stored("k").unwrap(), "xxxx");
        }
        write(&store, "k", "l", &secret(3 * ENTRY_MAX, "x")).unwrap();
        store.entries.borrow_mut().insert(part("k", Set::A, 1), vec![b'x'; 7]);
        assert!(read(&store, "k").is_err());
    }

    #[test]
    fn keys_that_differ_only_in_case_are_two() {
        let store = Short::default();
        write(&store, "github.com/Ann", "l", &secret(1, "x")).unwrap();
        write(&store, "github.com/ann", "l", &secret(2, "x")).unwrap();
        assert_eq!(store.stored("github.com/Ann").unwrap(), "x");
        assert_eq!(store.stored("github.com/ann").unwrap(), "xx");
        delete(&store, "github.com/ann").unwrap();
        assert_eq!(store.stored("github.com/Ann").unwrap(), "x");
    }

    proptest! {
        #[test]
        fn no_two_keys_share_a_name(one in ".{0,20}", other in ".{0,20}", number in 0..PARTS_MAX) {
            let same = head(&one).to_lowercase() == head(&other).to_lowercase();
            prop_assert_eq!(same, one == other);
            prop_assert_ne!(head(&one), part(&other, Set::A, number));
        }

        #[test]
        fn no_head_makes_reading_panic(content in proptest::collection::vec(any::<u8>(), 0..40)) {
            let store = Short::default();
            store.entries.borrow_mut().insert(head("k"), content);
            let _ = read(&store, "k");
        }
    }
}
