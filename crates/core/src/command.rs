//! Everything that changes a repository, as values: [`Repo::run`](crate::Repo::run) does them one after the other.
//!
//! In the app a command goes through `asking::work`, whose first argument are the [`words`](Command::words):
//!
//! ```text
//! let (repo, words) = (self.repo.clone(), command.words());
//! asking::work(words, self.qt_thread(), move |stop| async move { repo.run(command, stop).await }, |object, outcome| object.show(outcome));
//! ```
//!
//! What the user has to decide comes back as [`Outcome::Ask`]. Nothing was changed then, and the same command is run again with the answer in it.

use std::{path::PathBuf, sync::Arc};

use asya_for_git_git::{
    Carry, Checkout, Compared, ConfigKey, Delete, Ignored, Leaving, LockFile, MergeKind, Pull, PullBranch, ReadDiff, ResetKind,
    SeenChanges, Side, Step, Switch, Wanted,
};
use asya_for_git_model::{
    BranchName, CommitText, Failure, ObjectId, Operation, RefName, RemoteAddress, RemoteName, RepoPath, Revision, TagName,
};

use crate::Seen;

/// How the commit is made. Files and lines are those of [`CommitOptions::seen`], or else those that are chosen in the repository when [`Repo::run`](crate::Repo::run) is called.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitOptions {
    /// What the user saw at the press of the button, from [`Repo::seen`](crate::Repo::seen). Exactly that is committed, on that branch and after that commit, and nothing if something
    /// of it is another by now (`ChangedMeanwhile`). It is needed wherever a question stands between the button and the commit.
    pub seen: Option<Seen>,
    /// It takes the place of this one, from which the box was filled. If that is not the newest any more, nothing is done.
    pub amend: Option<ObjectId>,
    /// Without the hooks that could refuse it.
    pub without_hooks: bool,
    /// With a line that says who signs it off.
    pub sign_off: bool,
    /// Also without any change.
    pub empty: bool,
}

/// What waits in the middle, as the user saw it: [`Repo::waiting`](crate::Repo::waiting). If something else waits by the time the command runs, or it has got to
/// another step, nothing is done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Waiting {
    /// What it is and how far.
    pub operation: Operation,
    /// The branch that is checked out meanwhile, if there is one. After a squash Git lets the user switch.
    pub branch: Option<BranchName>,
    /// The commit that is checked out meanwhile.
    pub head: Option<ObjectId>,
}

/// Something that changes a repository.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// A commit of what is chosen. The draft of the message goes once it is made. With [`CommitOptions::amend`] it stays: it is that of the next commit.
    Commit(CommitText, CommitOptions),
    /// Undoes the newest commit, which the user saw. Its message becomes the draft if there is none.
    UndoCommit(ObjectId),
    /// Discards all changes of these files.
    Discard(Vec<RepoPath>),
    /// Discards changes that have no trash to go to, as they were when the user was asked. Only [`Ask::NoTrash`] gives this.
    DiscardForGood(SeenChanges),
    /// Discards lines of a diff that the user sees: [`DiffView::discard`](crate::DiffView::discard) makes it.
    DiscardLines {
        /// That diff.
        diff: Arc<ReadDiff>,
        /// For each hunk the places of the lines.
        lines: Vec<Vec<usize>>,
        /// The user knows that there is no trash for it.
        for_good: bool,
    },
    /// Takes files out of the index.
    Unstage(Vec<RepoPath>),
    /// Checks something out. Without `carry` the setting decides, and if that says so, the user.
    Switch {
        /// What.
        to: Switch,
        /// What becomes of open changes.
        carry: Option<Carry>,
    },
    /// Makes a branch.
    CreateBranch {
        /// Its name.
        name: BranchName,
        /// Where it begins. None: what is checked out.
        from: Option<Revision>,
        /// It follows `from`, a branch at a remote.
        follow: bool,
        /// It is checked out too, and this becomes of open changes. To let the setting or the user decide, it is made without and then goes through
        /// [`Command::Switch`].
        switch: Option<Carry>,
    },
    /// Gives a branch another name.
    RenameBranch {
        /// The old one.
        from: BranchName,
        /// The new one.
        to: BranchName,
    },
    /// Deletes a branch.
    DeleteBranch(Delete),
    /// Deletes a branch at a remote, which stood at this commit.
    DeleteRemoteBranch(RemoteName, BranchName, ObjectId),
    /// Checks out the branch of a pull request.
    CheckOutPullRequest(PullBranch, Carry),
    /// Puts all changes aside.
    Stash {
        /// Also if the branch has a stash, which goes then and can be taken back.
        replace: bool,
    },
    /// Brings a stash back.
    Unstash(ObjectId),
    /// Drops a stash.
    DropStash(ObjectId),
    /// Fetches one remote, or all.
    Fetch(Option<RemoteName>),
    /// Fetches and joins what the branch follows. Without a way the user's configuration decides, and if that says nothing, the user.
    Pull(Option<Pull>),
    /// The answer to [`Ask::Diverged`]: pulls in this way, if the branch of the question is still checked out.
    PullInto(BranchName, Pull),
    /// Sends the branch to the one it follows.
    Push {
        /// The branch that the user saw checked out.
        branch: BranchName,
        /// The hooks don't run.
        without_hooks: bool,
    },
    /// Replaces the branch at the remote, if it still stands at the commit that [`Repo::force_push`](crate::Repo::force_push) showed.
    ForcePush {
        /// The branch that the user saw checked out.
        branch: BranchName,
        /// Where it stands at the remote.
        seen: ObjectId,
    },
    /// Sends the branch that the user saw checked out to a remote that does not have it, and follows it there.
    Publish(RemoteName, BranchName),
    /// Sends these tags and nothing else.
    PushTags {
        /// Where to.
        remote: RemoteName,
        /// The tags.
        tags: Vec<TagName>,
        /// The hooks run.
        hooks: bool,
    },
    /// Merges a branch, which the user saw at this commit, into the one that is checked out.
    Merge {
        /// Its full name.
        other: RefName,
        /// Where it stood.
        seen: ObjectId,
        /// How.
        kind: MergeKind,
    },
    /// Makes the branch's commits again after this.
    Rebase(Revision),
    /// Copies commits, in this order, to what is checked out or to another branch.
    CherryPick(Vec<ObjectId>, Option<(BranchName, Carry)>),
    /// Makes commits that take back these, the newest first.
    Revert(Vec<ObjectId>),
    /// Makes the commits after `base` again: joined, renamed or in another order.
    Rewrite {
        /// The commit before them. None: they begin with the very first.
        base: Option<ObjectId>,
        /// The newest commit, as the user saw it.
        seen: ObjectId,
        /// The commits, the oldest first.
        steps: Vec<Step>,
        /// The new message.
        message: Option<CommitText>,
    },
    /// Moves the branch to another commit.
    Reset {
        /// That one.
        to: ObjectId,
        /// The newest one, as the user saw it.
        seen: ObjectId,
        /// What goes along.
        kind: ResetKind,
    },
    /// Takes one side of a file in conflict.
    SolveWith(RepoPath, Side),
    /// Takes files as they stand on the disk.
    MarkSolved {
        /// The files.
        files: Vec<RepoPath>,
        /// Also those with marks of a conflict in them.
        anyway: bool,
    },
    /// Goes on with what waits.
    GoOn {
        /// What the user saw waiting.
        waiting: Waiting,
        /// The message for the commit that waits.
        message: Option<String>,
        /// The hooks don't run.
        without_hooks: bool,
    },
    /// Leaves out the commit that waits.
    Skip(Waiting),
    /// Gives up what waits.
    GiveUp(Waiting),
    /// Sets a tag.
    CreateTag {
        /// Its name.
        name: TagName,
        /// The commit.
        at: ObjectId,
        /// Its message.
        message: Option<String>,
    },
    /// Deletes a tag, and the one at a remote.
    DeleteTag(TagName, Option<RemoteName>),
    /// Makes a worktree.
    AddWorktree(PathBuf, Checkout),
    /// Removes a worktree.
    RemoveWorktree {
        /// Its folder.
        folder: PathBuf,
        /// What [`Repo::leaving`](crate::Repo::leaving) said and the user was told.
        told: Leaving,
        /// The user knows that there is no trash for it.
        for_good: bool,
    },
    /// Moves a worktree.
    MoveWorktree {
        /// Its folder.
        from: PathBuf,
        /// The new one.
        to: PathBuf,
    },
    /// Locks a worktree with a reason, or unlocks it.
    LockWorktree(PathBuf, Option<String>),
    /// Takes away the entries of worktrees whose folders are gone.
    PruneWorktrees,
    /// Adds a remote.
    AddRemote(RemoteName, RemoteAddress),
    /// Gives a remote another address.
    ChangeRemote(RemoteName, RemoteAddress),
    /// Removes a remote.
    RemoveRemote(RemoteName),
    /// Adds to `.gitignore`.
    Ignore(Vec<Ignored>),
    /// Sets a setting of this repository, such as the name for commits here, or takes it out.
    Set(ConfigKey, Option<String>),
    /// Brings the submodules to where they belong.
    UpdateSubmodules,
    /// Fetches the large files of what is checked out.
    PullLargeFiles,
    /// Fetches what a file was and is in this comparison, which a partial clone left out: after a `ContentMissing` failure of [`Repo::diff`](crate::Repo::diff), which is asked again
    /// then.
    BringContents(Compared, Wanted),
    /// Lets Git LFS keep files from now on. All of it is done or nothing.
    TrackLargeFiles {
        /// What is written into `.gitattributes`.
        what: Vec<Ignored>,
        /// The files the user wants it for. It fails if one of them is not kept then.
        files: Vec<RepoPath>,
    },
    /// Removes a lock that [`Repo::lock`](crate::Repo::lock) showed, on the user's word.
    RemoveLock(LockFile),
    /// Takes back what a [`Done::undo`] or [`Repo::undos`](crate::Repo::undos) names.
    TakeBack(u64),
}

/// How a command ended, if it did not fail.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    /// It is done.
    Done(Done),
    /// The user has to decide.
    Ask(Ask),
}

/// What was done.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Done {
    /// A sentence for the banner: "Merged longer-bow into main." Empty for what is seen anyway. It has names of the repository in it, so it is plain text.
    pub words: String,
    /// What [`Command::TakeBack`] takes to undo it: the banner's way back. After a solved conflict was taken back it is the one that was solved before that, and the words
    /// say so.
    pub undo: Option<u64>,
    /// What was there before is kept under this number, but no single step brings it back: [`Repo::kept`](crate::Repo::kept) has the contents to look at.
    /// [`Command::TakeBack`] refuses it, so there is no "Undo" for it.
    pub kept: Option<u64>,
    /// What the user has to know beside it, each a sentence: a stash that is still there, a file that stayed, a remote that did not answer.
    pub notes: Vec<Note>,
    /// A part of it is still to be decided. What is told above was done all the same.
    pub ask: Option<Ask>,
}

/// Something that went otherwise than wanted, while the whole was done.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Note {
    /// The sentence.
    pub text: String,
    /// Why, if something failed.
    pub failure: Option<Failure>,
}

/// What the user has to decide. Nothing was changed, unless it says so.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ask {
    /// There are open changes: bring them or leave them here? Run it again with `carry`.
    Changes,
    /// This branch has a stash already, which would be replaced. With the user's yes this command is run.
    ReplaceStash(Box<Command>),
    /// There is no trash for these files, and they are as they were: gone for good?
    NoTrash {
        /// The files.
        files: Vec<RepoPath>,
        /// With the user's yes this is run. It is for these files with the content they have now, and for nothing else.
        then: Box<Command>,
    },
    /// There is no trash for the folder of this worktree.
    NoTrashForWorktree,
    /// The worktree is locked, for this reason, and has to be unlocked first.
    WorktreeLocked(Option<String>),
    /// Both sides have commits: merge or rebase? [`Command::PullInto`] is run with this branch and the way.
    Diverged {
        /// The branch the question is about.
        branch: BranchName,
        /// Commits only here.
        ahead: u32,
        /// Commits only there.
        behind: u32,
    },
    /// It waits in the repository until these are solved, and then for [`Command::GoOn`], [`Command::Skip`] or [`Command::GiveUp`].
    Solve {
        /// The files.
        conflicts: Vec<RepoPath>,
        /// Why it stopped, if not for a conflict: a hook, a signature, or a commit of which nothing is left.
        why: Option<Failure>,
    },
    /// These still have marks of a conflict; the others are solved. Take them anyway?
    Marks(Vec<RepoPath>),
    /// These submodules are not checked out here, or this system can't have a file of this name, so there is nothing to take as it stands: one side has to be chosen for each, with
    /// [`Command::SolveWith`]. The others are solved.
    ChooseSide(Vec<RepoPath>),
}

impl Command {
    /// What it does, for the dialog that asks whether to wait for it, and beside the bar in the toolbar: "Pushing to origin".
    #[must_use]
    pub fn words(&self) -> String {
        match self {
            Self::Commit(_, options) if options.amend.is_some() => "Changing the last commit".into(),
            Self::Commit(..) => "Committing".into(),
            Self::UndoCommit(_) => "Undoing the last commit".into(),
            Self::Discard(files) => format!("Discarding {}", files_of(files.len())),
            Self::DiscardForGood(seen) => format!("Discarding {}", files_of(seen.files().count())),
            Self::DiscardLines { diff, .. } => format!("Discarding lines of {}", diff.file().path.file_name()),
            Self::Unstage(files) => format!("Taking {} out of the index", files_of(files.len())),
            Self::Switch { to: Switch::Branch(name), .. } => format!("Switching to {name}"),
            Self::Switch { to: Switch::Commit(id), .. } => format!("Going to commit {}", id.short()),
            Self::CreateBranch { name, .. } => format!("Creating {name}"),
            Self::RenameBranch { from, .. } => format!("Renaming {from}"),
            Self::DeleteBranch(delete) => format!("Deleting {}", delete.name),
            Self::DeleteRemoteBranch(remote, name, _) => format!("Deleting {name} at {remote}"),
            Self::CheckOutPullRequest(request, _) => format!("Getting {}", request.name),
            Self::Stash { .. } => "Putting changes aside".into(),
            Self::Unstash(_) => "Bringing changes back".into(),
            Self::DropStash(_) => "Discarding stashed changes".into(),
            Self::Fetch(Some(remote)) => format!("Fetching {remote}"),
            Self::Fetch(None) => "Fetching".into(),
            Self::Pull(_) | Self::PullInto(..) => "Pulling".into(),
            Self::Push { .. } => "Pushing".into(),
            Self::ForcePush { .. } => "Force pushing".into(),
            Self::Publish(remote, branch) => format!("Publishing {branch} to {remote}"),
            Self::PushTags { remote, .. } => format!("Pushing tags to {remote}"),
            Self::Merge { other, .. } => format!("Merging {}", short(other)),
            Self::Rebase(_) => "Rebasing".into(),
            Self::CherryPick(commits, _) => format!("Cherry-picking {}", commits_of(commits.len())),
            Self::Revert(commits) => format!("Reverting {}", commits_of(commits.len())),
            Self::Rewrite { .. } => "Rewriting commits".into(),
            Self::Reset { to, .. } => format!("Resetting to {}", to.short()),
            Self::SolveWith(file, _) => format!("Solving {}", file.file_name()),
            Self::MarkSolved { files, .. } => format!("Solving {}", files_of(files.len())),
            Self::GoOn { .. } => "Going on".into(),
            Self::Skip(_) => "Leaving a commit out".into(),
            Self::GiveUp(_) => "Giving it up".into(),
            Self::CreateTag { name, .. } => format!("Creating the tag {name}"),
            Self::DeleteTag(name, _) => format!("Deleting the tag {name}"),
            Self::AddWorktree(..) => "Creating a worktree".into(),
            Self::RemoveWorktree { .. } => "Deleting a worktree".into(),
            Self::MoveWorktree { .. } => "Moving a worktree".into(),
            Self::LockWorktree(_, Some(_)) => "Locking a worktree".into(),
            Self::LockWorktree(_, None) => "Unlocking a worktree".into(),
            Self::PruneWorktrees => "Tidying worktrees".into(),
            Self::AddRemote(name, _) => format!("Adding {name}"),
            Self::ChangeRemote(name, _) => format!("Changing {name}"),
            Self::RemoveRemote(name) => format!("Removing {name}"),
            Self::Ignore(_) => "Changing .gitignore".into(),
            Self::Set(..) => "Changing a setting".into(),
            Self::UpdateSubmodules => "Updating submodules".into(),
            Self::PullLargeFiles => "Getting large files".into(),
            Self::BringContents(_, file) => format!("Getting {}", file.path.file_name()),
            Self::TrackLargeFiles { .. } => "Setting up Git LFS".into(),
            Self::RemoveLock(_) => "Removing a lock".into(),
            Self::TakeBack(_) => "Undoing".into(),
        }
    }

    /// Whether it goes by what is checked out without naming it. Then it is meant for the branch that the user saw, and for no other.
    pub(crate) const fn is_for_what_is_checked_out(&self) -> bool {
        matches!(
            self,
            Self::Commit(..)
                | Self::UndoCommit(_)
                | Self::Stash { .. }
                | Self::Pull(_)
                | Self::Merge { .. }
                | Self::Rebase(_)
                | Self::CherryPick(_, None)
                | Self::Revert(_)
                | Self::Rewrite { .. }
                | Self::Reset { .. }
        )
    }

    /// Whether it can check out other commits, and the submodules go along. A commit, or what only changes the index, takes none along: where they stand is then
    /// the change itself.
    pub(crate) const fn moves_submodules(&self) -> bool {
        match self {
            Self::Switch { .. }
            | Self::CheckOutPullRequest(..)
            | Self::Pull(_)
            | Self::PullInto(..)
            | Self::Merge { .. }
            | Self::Rebase(_)
            | Self::CherryPick(..)
            | Self::Revert(_)
            | Self::Rewrite { .. }
            | Self::GoOn { .. }
            | Self::Skip(_)
            | Self::GiveUp(_)
            | Self::Reset { kind: ResetKind::Hard, .. } => true,
            Self::CreateBranch { switch, .. } => switch.is_some(),
            _ => false,
        }
    }

    /// Whether it may reach a remote, and so may need the sign-in. In a partial clone that is everything that brings files or old versions of them
    /// here: what is missing is fetched first.
    pub(crate) const fn may_reach_a_remote(&self) -> bool {
        match self {
            Self::DeleteRemoteBranch(..)
            | Self::CheckOutPullRequest(..)
            | Self::Fetch(_)
            | Self::Pull(_)
            | Self::PullInto(..)
            | Self::Push { .. }
            | Self::ForcePush { .. }
            | Self::Publish(..)
            | Self::PushTags { .. }
            | Self::UpdateSubmodules
            | Self::PullLargeFiles
            | Self::BringContents(..)
            | Self::Discard(_)
            | Self::DiscardForGood(_)
            | Self::DiscardLines { .. }
            | Self::Switch { .. }
            | Self::Unstash(_)
            | Self::Merge { .. }
            | Self::Rebase(_)
            | Self::CherryPick(..)
            | Self::Revert(_)
            | Self::Rewrite { .. }
            | Self::Reset { .. }
            | Self::SolveWith(..)
            | Self::GoOn { .. }
            | Self::Skip(_)
            | Self::GiveUp(_)
            | Self::AddWorktree(..)
            | Self::Stash { .. }
            | Self::TakeBack(_) => true,
            Self::CreateBranch { switch, .. } => switch.is_some(),
            Self::DeleteBranch(delete) => delete.at_remote.is_some(),
            Self::DeleteTag(_, remote) => remote.is_some(),
            _ => false,
        }
    }
}

/// The name of a branch or tag for people.
pub(crate) fn short(name: &RefName) -> String {
    let whole = name.to_string();
    ["refs/heads/", "refs/remotes/", "refs/tags/"].iter().find_map(|start| whole.strip_prefix(start)).unwrap_or(&whole).to_owned()
}

pub(crate) fn files_of(number: usize) -> String {
    format!("{number} {}", if number == 1 { "file" } else { "files" })
}

pub(crate) fn commits_of(number: usize) -> String {
    format!("{number} {}", if number == 1 { "commit" } else { "commits" })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn words_say_what_runs() {
        let name = || BranchName::new("longer-bow").unwrap();
        let merge = Command::Merge {
            other: name().to_ref_at(&RemoteName::origin()),
            seen: ObjectId::parse(&"a".repeat(40)).unwrap(),
            kind: MergeKind::Merge,
        };
        assert_eq!(merge.words(), "Merging origin/longer-bow");
        assert_eq!(Command::Switch { to: Switch::Branch(name()), carry: None }.words(), "Switching to longer-bow");
        let discard = |names: &[&str]| Command::Discard(names.iter().map(|name| RepoPath::new(*name).unwrap()).collect());
        assert_eq!((discard(&["a"]).words(), discard(&["a", "b"]).words()), ("Discarding 1 file".into(), "Discarding 2 files".into()));
    }

    #[test]
    fn only_what_may_reach_a_remote_gets_the_sign_in() {
        let delete = |at_remote| Command::DeleteBranch(Delete { name: BranchName::new("x").unwrap(), not_merged: false, at_remote });
        assert!(!delete(None).may_reach_a_remote());
        let there = (RemoteName::origin(), BranchName::new("x").unwrap(), ObjectId::parse(&"a".repeat(40)).unwrap());
        assert!(delete(Some(there)).may_reach_a_remote());
        // A partial clone fetches what these need.
        assert!(Command::Pull(None).may_reach_a_remote() && Command::Stash { replace: false }.may_reach_a_remote());
        let parts =
            [(Command::Stash { replace: false }, true), (Command::Fetch(None), false), (Command::CherryPick(Vec::new(), None), true)];
        for (command, is_for_it) in parts {
            assert_eq!(command.is_for_what_is_checked_out(), is_for_it, "{command:?}");
        }
        assert!(Command::Rebase(Revision::Head).may_reach_a_remote());
        assert!(!Command::PruneWorktrees.may_reach_a_remote());
    }
}
