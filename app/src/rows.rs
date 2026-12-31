//! From one list to the next with the fewest changes, so that a view keeps its place, its choice and its delegates (docs/ARCHITECTURE.md §4).

use std::{
    collections::{HashMap, HashSet},
    hash::Hash,
};

/// A row of a list. Two rows with the same key are the same thing, maybe changed; a key is only once in a list.
pub trait Row: Clone + PartialEq {
    /// What it is known by.
    type Key: Eq + Hash;

    /// Its key.
    fn key(&self) -> Self::Key;
}

/// One change of a list. They count one after the other: each is about the list as the ones before left it.
#[derive(Debug, Clone, PartialEq)]
pub enum Step<R> {
    /// The rows from `first` to `last` go.
    Remove {
        /// The first.
        first: usize,
        /// The last.
        last: usize,
    },
    /// These come, the first of them at this place.
    Insert(usize, Vec<R>),
    /// One goes from one place to another; both are counted without it.
    Move {
        /// Where it was.
        from: usize,
        /// Where it is then.
        to: usize,
    },
    /// These stand where rows with the same keys were, the first of them at this place.
    Change(usize, Vec<R>),
    /// Everything is another list: more moved than a view could follow.
    Replace(Vec<R>),
}

/// After so many moves it is quicker, and no worse to look at, to show the list anew.
const MOVES: usize = 200;

impl<R> Step<R> {
    /// Does it to `rows`.
    pub fn apply(self, rows: &mut Vec<R>) {
        match self {
            Self::Remove { first, last } => drop(rows.drain(first..=last)),
            Self::Insert(at, new) => drop(rows.splice(at..at, new)),
            Self::Move { from, to } => {
                let row = rows.remove(from);
                rows.insert(to, row);
            }
            Self::Change(at, new) => drop(rows.splice(at..at + new.len(), new)),
            Self::Replace(new) => *rows = new,
        }
    }
}

/// What makes `new` of `old`.
#[must_use]
pub fn steps<R: Row>(old: &[R], new: &[R]) -> Vec<Step<R>> {
    let places: HashMap<R::Key, usize> = new.iter().enumerate().map(|(place, row)| (row.key(), place)).collect();
    let known: HashSet<R::Key> = old.iter().map(Row::key).collect();
    if places.len() != new.len() || known.len() != old.len() {
        // A key twice: nobody can say which one it is.
        return vec![Step::Replace(new.to_vec())];
    }
    let mut steps = Vec::new();
    // The place in `new` of each row that is there now.
    let mut now = Vec::with_capacity(old.len());
    let mut gone: Option<(usize, usize)> = None;
    for row in old {
        if let Some(place) = places.get(&row.key()) {
            if let Some((first, last)) = gone.take() {
                steps.push(Step::Remove { first, last });
            }
            now.push(*place);
        } else {
            gone = Some(gone.map_or((now.len(), now.len()), |(first, last)| (first, last + 1)));
        }
    }
    if let Some((first, last)) = gone {
        steps.push(Step::Remove { first, last });
    }

    // Those that stay, in their new order. A row that sorts late goes there itself instead of all others passing it.
    let mut wanted = now.clone();
    wanted.sort_unstable();
    let ranks: HashMap<usize, usize> = wanted.iter().enumerate().map(|(rank, place)| (*place, rank)).collect();
    let mut moves = 0;
    let mut at = 0;
    while at < now.len() {
        if now[at] == wanted[at] {
            at += 1;
            continue;
        }
        if moves == MOVES {
            return vec![Step::Replace(new.to_vec())];
        }
        moves += 1;
        let (from, to) = if now.get(at + 1) == Some(&wanted[at]) {
            (at, ranks[&now[at]])
        } else {
            // It is behind: all before are in their places.
            (now.iter().position(|place| *place == wanted[at]).unwrap_or(at), at)
        };
        let place = now.remove(from);
        now.insert(to, place);
        steps.push(Step::Move { from, to });
    }

    let stays: HashSet<usize> = wanted.into_iter().collect();
    let mut at = 0;
    while at < new.len() {
        let end = (at..new.len()).find(|place| stays.contains(place)).unwrap_or(new.len());
        if end > at {
            steps.push(Step::Insert(at, new[at..end].to_vec()));
        }
        at = end + 1;
    }

    let before: HashMap<R::Key, &R> = old.iter().map(|row| (row.key(), row)).collect();
    let is_changed = |row: &R| before.get(&row.key()).is_some_and(|old| *old != row);
    let mut at = 0;
    while at < new.len() {
        let end = at + new[at..].iter().take_while(|row| is_changed(row)).count();
        if end > at {
            steps.push(Step::Change(at, new[at..end].to_vec()));
        }
        at = end + 1;
    }
    steps
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    impl Row for (u16, u8) {
        type Key = u16;

        fn key(&self) -> u16 {
            self.0
        }
    }

    fn list(keys: &[u16]) -> Vec<(u16, u8)> {
        keys.iter().map(|key| (*key, 0)).collect()
    }

    fn after(old: &[(u16, u8)], steps: Vec<Step<(u16, u8)>>) -> Vec<(u16, u8)> {
        let mut rows = old.to_vec();
        for step in steps {
            step.apply(&mut rows);
        }
        rows
    }

    #[test]
    fn only_what_differs_is_told() {
        assert!(steps(&list(&[1, 2, 3]), &list(&[1, 2, 3])).is_empty());
        assert_eq!(steps(&list(&[1, 2, 3, 4]), &list(&[1, 4])), [Step::Remove { first: 1, last: 2 }]);
        assert_eq!(steps(&list(&[1, 4]), &list(&[1, 2, 3, 4])), [Step::Insert(1, list(&[2, 3]))]);
        assert_eq!(steps(&list(&[1, 2]), &[(1, 0), (2, 9)]), [Step::Change(1, vec![(2, 9)])]);
        // Gone and come at one place: the view keeps what is around.
        assert_eq!(steps(&list(&[1, 2, 3]), &list(&[1, 5, 3])), [Step::Remove { first: 1, last: 1 }, Step::Insert(1, list(&[5]))]);
    }

    #[test]
    fn one_that_moves_is_one_move() {
        assert_eq!(steps(&list(&[1, 2, 3, 4]), &list(&[4, 1, 2, 3])), [Step::Move { from: 3, to: 0 }]);
        assert_eq!(steps(&list(&[1, 2, 3, 4]), &list(&[2, 3, 4, 1])), [Step::Move { from: 0, to: 3 }]);
    }

    #[test]
    fn a_list_in_another_order_is_shown_anew() {
        let old: Vec<_> = (0..2_000).map(|key| (key, 0)).collect();
        let new: Vec<_> = old.iter().rev().copied().collect();
        assert_eq!(steps(&old, &new), [Step::Replace(new.clone())]);
    }

    #[test]
    fn a_key_that_is_there_twice_harms_nothing() {
        let new = list(&[1, 1, 2]);
        assert_eq!(after(&list(&[2, 1]), steps(&list(&[2, 1]), &new)), new);
        assert_eq!(after(&new, steps(&new, &list(&[2]))), list(&[2]));
    }

    proptest! {
        #[test]
        fn the_steps_always_lead_there(
            old in proptest::collection::hash_map(0_u16..40, any::<u8>(), 0..30),
            new in proptest::collection::vec((0_u16..40, any::<u8>()), 0..30),
        ) {
            let old: Vec<_> = old.into_iter().collect();
            prop_assert_eq!(after(&old, steps(&old, &new)), new);
        }

        #[test]
        fn a_shuffled_list_as_well(new in Just((0_u16..60).map(|key| (key, 0_u8)).collect::<Vec<_>>()).prop_shuffle()) {
            let old = list(&(0..60).collect::<Vec<_>>());
            prop_assert_eq!(after(&old, steps(&old, &new)), new);
        }
    }
}
