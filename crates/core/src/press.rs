//! What the user saw when they pressed a button, for a command that is given only after a question.

use std::{fmt, sync::Arc};

use asya_for_git_git::{Looked, Part, Picked};
use asya_for_git_model::{BranchName, Head, ObjectId, Operation};

use crate::Repo;

/// A commit as it was seen: the branch, the commit it stands at, what waits, the chosen files and lines, and how those files stood on the disk. It is made by [`Repo::seen`] and goes
/// into [`CommitOptions::seen`](crate::CommitOptions::seen). Copies are cheap, and two are the same if a commit of both would be.
#[derive(Clone, PartialEq, Eq)]
pub struct Seen(Arc<Inside>);

#[derive(PartialEq, Eq)]
struct Inside {
    head: Head,
    operation: Option<Operation>,
    picks: Vec<Picked>,
    looked: Looked,
}

/// Names and lines don't belong into a log.
impl fmt::Debug for Seen {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Seen").field("picks", &self.0.picks.len()).finish_non_exhaustive()
    }
}

impl Seen {
    pub(crate) fn branch(&self) -> Option<&BranchName> {
        self.0.head.branch()
    }

    pub(crate) fn head(&self) -> Option<&ObjectId> {
        self.0.head.commit()
    }

    pub(crate) fn operation(&self) -> Option<&Operation> {
        self.0.operation.as_ref()
    }

    pub(crate) fn picks(&self) -> &[Picked] {
        &self.0.picks
    }

    pub(crate) fn looked(&self) -> &Looked {
        &self.0.looked
    }
}

impl Repo {
    /// What the user sees now, to be taken at the press of a button, before anything is asked. The list, the chosen lines and their diffs are those of the last look at the
    /// repository. What `git` tells there has no size and no time of a file, so for files that are chosen whole these are read here, beside the caller's thread: what was written between
    /// that last look and this call belongs to what was seen, as it does in a commit without a question. What is written later does not.
    ///
    /// None if the repository was not read yet or is closed. Nothing should be committed then: without it a commit takes what is chosen when it runs.
    pub async fn seen(&self) -> Option<Seen> {
        let taken = self.taken();
        let status = taken.status()?;
        let picks = taken.picks()?;
        let whole = picks.iter().filter(|picked| picked.part == Part::Whole);
        let files: Vec<_> = whole.flat_map(|picked| std::iter::once(&picked.file.path).chain(&picked.file.from)).cloned().collect();
        let files = &files;
        let looked = self.read(|repository| async move { repository.look_at(files).await }).await.ok()?;
        Some(Seen(Arc::new(Inside { head: status.head.clone(), operation: status.operation.clone(), picks, looked })))
    }
}
