//! Lists that come in pages.

use std::{collections::HashSet, sync::Arc};

use url::Url;

use crate::reading::Each;

/// A part of a list, and where it goes on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Page<T> {
    /// What is on it. A page may be empty and still have a next one.
    pub items: Vec<T>,
    /// To be given back for the next one. None: this was the last.
    pub next: Option<Mark>,
    /// How many more there are in this place that the service didn't tell in full or in a way that can be read. They are not in `items`.
    pub left_out: usize,
}

impl<T> Page<T> {
    pub(crate) fn last(items: Vec<T>) -> Self {
        Self { items, next: None, left_out: 0 }
    }

    /// A page of what `read` makes of each. None is left out.
    pub(crate) fn of<S>(Each(all, lost): Each<S>, read: impl FnMut(S) -> Option<T>, next: Option<Mark>) -> Self {
        let count = all.len() + lost;
        let items: Vec<T> = all.into_iter().filter_map(read).collect();
        Self { left_out: count - items.len(), items, next }
    }
}

/// Where a list goes on. It means something only to the call it came from, of the same service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark(pub(crate) Place);

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Place {
    /// An address of the service's own, checked before it is asked.
    At(Url),
    /// GraphQL's word for a place in a list.
    Cursor(String),
    /// Data Center counts.
    Start(u64, Writable),
    /// Bitbucket Cloud has a list for each workspace: those still to come, and where the first of them goes on.
    Workspaces { left: Vec<String>, at: Option<Url>, writable: Writable },
}

/// The repositories the account may push to, where the list itself doesn't say. None: not asked yet.
pub(crate) type Writable = Option<Arc<Pushable>>;

/// The keys of the repositories the account may push to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Pushable {
    pub(crate) keys: HashSet<String>,
    /// All of them are here, so one that isn't may not be pushed to.
    pub(crate) is_whole: bool,
}

impl Pushable {
    /// None if it isn't told.
    pub(crate) fn has(&self, key: &str) -> Option<bool> {
        if self.keys.contains(key) { Some(true) } else { self.is_whole.then_some(false) }
    }
}

impl Mark {
    pub(crate) fn cursor(&self) -> Option<&str> {
        if let Place::Cursor(cursor) = &self.0 { Some(cursor) } else { None }
    }

    pub(crate) fn url(&self) -> Option<&Url> {
        if let Place::At(url) = &self.0 { Some(url) } else { None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_missing_in_a_part_of_the_list_is_not_forbidden() {
        let mut may = Pushable { keys: HashSet::from(["a/b".to_owned()]), is_whole: true };
        assert_eq!((may.has("a/b"), may.has("a/c")), (Some(true), Some(false)));
        may.is_whole = false;
        assert_eq!((may.has("a/b"), may.has("a/c")), (Some(true), None));
    }
}
