//! Answers that are asked for again and again, kept in memory so that the service can say "nothing new" (`ETag`).

use std::{collections::VecDeque, sync::Arc};

use asya_for_git_model::AccountId;
use reqwest::header::{HeaderMap, HeaderValue};

/// The most answers, the most bytes of all, and the most of one.
const MOST: usize = 64;
const BYTES: usize = 4 * 1024 * 1024;
const LARGEST: usize = 1024 * 1024;

/// An answer that is kept.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub(crate) etag: HeaderValue,
    pub(crate) headers: HeaderMap,
    pub(crate) body: Arc<[u8]>,
}

/// Who asked for what. Nobody gets an answer that was given to somebody else.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Key {
    pub(crate) account: AccountId,
    pub(crate) url: String,
}

/// The answers, the longest unused first.
#[derive(Debug, Default)]
pub(crate) struct Cache {
    kept: VecDeque<(Key, Kept)>,
    bytes: usize,
}

impl Cache {
    pub(crate) fn get(&mut self, key: &Key) -> Option<Kept> {
        let at = self.kept.iter().position(|(own, _)| own == key)?;
        let entry = self.kept.remove(at)?;
        let kept = entry.1.clone();
        self.kept.push_back(entry);
        Some(kept)
    }

    pub(crate) fn put(&mut self, key: Key, answer: Kept) {
        if let Some(at) = self.kept.iter().position(|(own, _)| *own == key)
            && let Some((_, old)) = self.kept.remove(at)
        {
            self.bytes -= old.body.len();
        }
        if answer.body.len() > LARGEST {
            return;
        }
        self.bytes += answer.body.len();
        self.kept.push_back((key, answer));
        while self.kept.len() > MOST || self.bytes > BYTES {
            let Some((_, old)) = self.kept.pop_front() else { break };
            self.bytes -= old.body.len();
        }
    }

    /// Drops everything an account was told.
    pub(crate) fn forget(&mut self, account: &AccountId) {
        self.kept.retain(|(key, _)| key.account != *account);
        self.bytes = self.kept.iter().map(|(_, kept)| kept.body.len()).sum();
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{Host, ServiceKind};

    use super::*;

    fn key(user: &str, url: &str) -> Key {
        let host = Host::parse("git.example").unwrap();
        Key { account: AccountId { service: ServiceKind::GitLab, host, user: user.to_owned() }, url: url.to_owned() }
    }

    fn answer(size: usize) -> Kept {
        Kept { etag: HeaderValue::from_static("\"a\""), headers: HeaderMap::new(), body: vec![0; size].into() }
    }

    #[test]
    fn the_longest_unused_goes_first() {
        let mut cache = Cache::default();
        for number in 0..MOST {
            cache.put(key("7", &number.to_string()), answer(1));
        }
        assert!(cache.get(&key("7", "0")).is_some());
        cache.put(key("7", "new"), answer(1));
        assert!(cache.get(&key("7", "0")).is_some() && cache.get(&key("7", "new")).is_some());
        assert!(cache.get(&key("7", "1")).is_none());
        assert_eq!((cache.kept.len(), cache.bytes), (MOST, MOST));
    }

    #[test]
    fn it_has_an_end() {
        let mut cache = Cache::default();
        for number in 0..10 {
            cache.put(key("7", &number.to_string()), answer(LARGEST));
        }
        assert_eq!((cache.kept.len(), cache.bytes), (4, BYTES));
        // Too large to be kept: what was there before counts no longer either.
        cache.put(key("7", "9"), answer(LARGEST + 1));
        assert!(cache.get(&key("7", "9")).is_none());
        assert_eq!(cache.bytes, 3 * LARGEST);
    }

    #[test]
    fn who_signs_out_leaves_nothing_behind() {
        let mut cache = Cache::default();
        for (user, url) in [("7", "a"), ("8", "a"), ("7", "b")] {
            cache.put(key(user, url), answer(10));
        }
        cache.forget(&key("7", "").account);
        assert!(cache.get(&key("7", "a")).is_none() && cache.get(&key("7", "b")).is_none());
        assert!(cache.get(&key("8", "a")).is_some());
        assert_eq!(cache.bytes, 10);
    }
}
