//! Pictures of authors, kept while the app runs. Nothing of them is written to the disk.

use std::{
    collections::{HashMap, VecDeque},
    sync::Arc,
};

use asya_for_git_model::AccountId;
use asya_for_git_services::Picture;
use tokio::sync::OnceCell;

/// So many are kept. Each is small: the services give them for a size of a few dozen pixels.
const MOST: usize = 500;

/// Who is meant: the account that asks, and the address in the commit.
type Key = (AccountId, String);

/// None in it: the service has none.
type Face = Arc<OnceCell<Option<Picture>>>;

/// Who was asked for, the oldest first.
#[derive(Default)]
pub(crate) struct Faces {
    known: HashMap<Key, Face>,
    order: VecDeque<Key>,
}

impl Faces {
    /// The place of somebody's picture. Whoever finds it empty fills it, and all others wait for that one answer.
    pub(crate) fn of(&mut self, key: Key) -> Face {
        if let Some(face) = self.known.get(&key) {
            return Arc::clone(face);
        }
        if self.order.len() >= MOST
            && let Some(oldest) = self.order.pop_front()
        {
            self.known.remove(&oldest);
        }
        let face = Face::default();
        self.order.push_back(key.clone());
        self.known.insert(key, Arc::clone(&face));
        face
    }

    /// Somebody signed out.
    pub(crate) fn forget(&mut self, account: &AccountId) {
        self.known.retain(|(of, _), _| of != account);
        self.order.retain(|(of, _)| of != account);
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{Host, ServiceKind};

    use super::*;

    #[test]
    fn they_do_not_grow_without_end_and_go_with_the_account() {
        let account = |user: &str| AccountId { service: ServiceKind::GitHub, host: Host::parse("github.com").unwrap(), user: user.into() };
        let mut faces = Faces::default();
        let first = faces.of((account("1"), "0@boats.example".into()));
        assert!(Arc::ptr_eq(&first, &faces.of((account("1"), "0@boats.example".into()))));
        for number in 1..=MOST {
            faces.of((account("1"), format!("{number}@boats.example")));
        }
        assert_eq!((faces.known.len(), faces.order.len()), (MOST, MOST));
        assert!(!Arc::ptr_eq(&first, &faces.of((account("1"), "0@boats.example".into()))));
        faces.of((account("2"), "a@boats.example".into()));
        faces.forget(&account("1"));
        assert_eq!((faces.known.len(), faces.order.len()), (1, 1));
    }
}
