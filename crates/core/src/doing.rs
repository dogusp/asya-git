//! What each command does with the engine, and how its answer is told: done, or something for the user to decide.

use std::{
    path::PathBuf,
    sync::{Arc, Mutex},
};

use asya_for_git_git::{
    Carry, CommitRequest, Control, Discarded, Gone, Joined, Lease, Pulled, Push, Removed, Repository, Solved, Switch, Switched, ToTrash,
    Trashed,
};
use asya_for_git_model::{BranchName, Change, CommitText, Failure, FailureKind, Head, RemoteName, RepoPath, Status, TagName, Transport};
use asya_for_git_store::{Draft, Moment, OnSwitch};

use crate::{
    Ask, Command, CommitOptions, Done, Note, Outcome, Repo, Trash,
    command::{commits_of, files_of, short},
    lock,
};

/// Nothing but done: it is seen anyway.
fn done() -> Result<Outcome, Failure> {
    Ok(Outcome::Done(Done::default()))
}

fn said(words: impl Into<String>, undo: Option<u64>) -> Result<Outcome, Failure> {
    Ok(Outcome::Done(Done { words: words.into(), undo, notes: Vec::new() }))
}

fn note(text: impl Into<String>, failure: Option<Failure>) -> Note {
    Note { text: text.into(), failure }
}

fn changed_meanwhile() -> Failure {
    Failure::new(FailureKind::ChangedMeanwhile)
}

/// Where the engine takes files to, and what Windows deleted although it was asked for the Recycle Bin.
struct Bin {
    to: Box<ToTrash>,
    deleted: Arc<Mutex<Vec<PathBuf>>>,
}

impl Bin {
    fn new(trash: &Trash) -> Self {
        let (trash, deleted) = (Arc::clone(trash), Arc::<Mutex<Vec<PathBuf>>>::default());
        let list = Arc::clone(&deleted);
        let to = move |paths: Vec<PathBuf>| -> std::pin::Pin<Box<dyn Future<Output = Trashed> + Send>> {
            let (trash, list) = (Arc::clone(&trash), Arc::clone(&list));
            Box::pin(async move {
                let outcome = trash(paths).await;
                lock(&list).extend(outcome.deleted);
                Trashed { stayed: outcome.stayed.into_iter().map(|stayed| stayed.path).collect() }
            })
        };
        Self { to: Box::new(to), deleted }
    }

    fn gone(&self, for_good: bool) -> Gone<'_> {
        if for_good { Gone::ForGood } else { Gone::Trash(&*self.to) }
    }

    fn notes(&self) -> Vec<Note> {
        let deleted = lock(&self.deleted);
        let text = || format!("The system deleted {} for good instead of moving them to the trash.", files_of(deleted.len()));
        if deleted.is_empty() { Vec::new() } else { vec![note(text(), None)] }
    }
}

/// How a merge, a rebase and the like ended.
fn joined(joined: Joined, words: impl Into<String>) -> Result<Outcome, Failure> {
    match joined {
        Joined::UpToDate => said("Everything is up to date.", None),
        Joined::Done { undo } => said(words, Some(undo)),
        Joined::Stopped { conflicts, why } => Ok(Outcome::Ask(Ask::Solve { conflicts, why })),
    }
}

/// A stash was to be made where there is one already.
fn or_replace<T>(answer: Result<T, Failure>, carry: Carry) -> Result<Result<T, Ask>, Failure> {
    match answer {
        Ok(done) => Ok(Ok(done)),
        Err(failure) if carry == (Carry::Stash { replace: false }) && matches!(failure.kind, FailureKind::Exists(_)) => {
            Ok(Err(Ask::ReplaceStash))
        }
        Err(failure) => Err(failure),
    }
}

fn solved(answer: Result<Solved, Failure>) -> Result<Outcome, Failure> {
    match answer {
        Ok(Solved { marks }) if marks.is_empty() => done(),
        Ok(Solved { marks }) => Ok(Outcome::Ask(Ask::Marks(marks))),
        Err(Failure { kind: FailureKind::Conflicts(submodules), .. }) => Ok(Outcome::Ask(Ask::ChooseSide(submodules))),
        Err(failure) => Err(failure),
    }
}

fn discarded(answer: Discarded, bin: &Bin) -> Result<Outcome, Failure> {
    let Discarded { undo, no_trash, blocked, cancelled, failure } = answer;
    let mut notes = bin.notes();
    if !blocked.is_empty() {
        notes.push(note(format!("{} stayed deleted, because other files stand in their place.", files_of(blocked.len())), None));
    }
    if cancelled {
        notes.push(note("It was stopped. What is still listed was not discarded.", None));
    }
    if let Some(failure) = failure {
        notes.push(note("Not everything was discarded.", Some(failure)));
    }
    if !no_trash.is_empty() && notes.is_empty() {
        return Ok(Outcome::Ask(Ask::NoTrash(no_trash)));
    }
    if !no_trash.is_empty() {
        notes.push(note(format!("There is no trash for {}, so they were kept.", files_of(no_trash.len())), None));
    }
    Ok(Outcome::Done(Done { words: String::new(), undo, notes }))
}

impl Repo {
    #[allow(clippy::too_many_lines, reason = "one arm for each command, and none can be forgotten")]
    pub(crate) async fn perform(&self, command: &Command, git: &Repository, control: &Control) -> Result<Outcome, Failure> {
        match command {
            Command::Commit(text, options) => self.commit(text, options, git, control).await,
            Command::UndoCommit(seen) => {
                let message = git.commits(std::slice::from_ref(seen)).await?.pop();
                let undo = git.undo_commit(seen, control).await?;
                if let Some(commit) = message
                    && self.draft().is_none_or(|draft| draft.is_empty())
                {
                    let people = commit.co_authors.iter().map(|person| format!("{} <{}>", person.name, person.email)).collect();
                    self.keep_draft(Draft::new(commit.summary, commit.body, people));
                }
                said("The commit was undone. Its changes are still here.", Some(undo))
            }
            Command::Discard { files, for_good } => {
                let changes = self.changes_of(files)?;
                let bin = Bin::new(&self.0.core.parts.trash);
                discarded(git.discard(&changes, bin.gone(*for_good), control).await?, &bin)
            }
            Command::DiscardLines { file, lines, for_good } => {
                let diff = self.shown_diff(file).ok_or_else(changed_meanwhile)?;
                let bin = Bin::new(&self.0.core.parts.trash);
                discarded(git.discard_lines(&diff, lines, bin.gone(*for_good), control).await?, &bin)
            }
            Command::Unstage(files) => git.unstage(files, control).await.and_then(|()| done()),
            Command::Switch { to, carry } => self.switch(to, *carry, git, control).await,
            Command::CreateBranch { name, from, follow, switch } => {
                git.create_branch(name, from.as_ref(), *follow, control).await?;
                // Before the first commit there is only the name, which is changed already.
                if switch.is_none() || git.status(1).await?.status.head.branch() == Some(name) {
                    return done();
                }
                match self.switch(&Switch::Branch(name.clone()), *switch, git, control).await {
                    Err(failure) => {
                        let notes = vec![note(format!("{name} was created, but not checked out."), Some(failure))];
                        Ok(Outcome::Done(Done { notes, ..Done::default() }))
                    }
                    outcome => outcome,
                }
            }
            Command::RenameBranch { from, to } => {
                git.rename_branch(from, to, control).await?;
                self.0.core.change_saved(self.0.id, |saved| {
                    saved.forget_branch(from);
                    saved.use_branch(to.clone());
                });
                done()
            }
            Command::DeleteBranch(delete) => {
                let undo = git.delete_branch(delete, control).await?;
                self.0.core.change_saved(self.0.id, |saved| saved.forget_branch(&delete.name));
                said(format!("Deleted {}.", delete.name), Some(undo))
            }
            Command::DeleteRemoteBranch(remote, name, seen) => {
                let undo = git.delete_remote_branch(remote, name, seen, control).await?;
                said(format!("Deleted {name} at {remote}."), Some(undo))
            }
            Command::CheckOutPullRequest(request, carry) => {
                match or_replace(git.check_out_pull_request(request, *carry, control).await, *carry)? {
                    Ok(switched) => self.switched(switched),
                    Err(ask) => Ok(Outcome::Ask(ask)),
                }
            }
            Command::Stash { replace } => match or_replace(git.stash(*replace, control).await, Carry::Stash { replace: *replace })? {
                Ok(_) => said("Your changes are put aside.", None),
                Err(ask) => Ok(Outcome::Ask(ask)),
            },
            Command::Unstash(stash) => match git.unstash(stash, control).await {
                Ok(undo) => said("Your changes are back.", undo),
                Err(Failure { kind: FailureKind::Conflicts(conflicts), .. }) => {
                    let text = "The stash came back with conflicts. It is kept until you discard it.";
                    Ok(Outcome::Done(Done {
                        notes: vec![note(text, Some(Failure::new(FailureKind::Conflicts(conflicts))))],
                        ..Done::default()
                    }))
                }
                Err(failure) => Err(failure),
            },
            Command::DropStash(stash) => said("The stashed changes were discarded.", Some(git.drop_stash(stash, control).await?)),
            Command::CherryPick(commits, onto) => {
                let to = onto.as_ref().map(|(name, carry)| (name, *carry));
                let carry = to.map_or(Carry::Bring, |(_, carry)| carry);
                let words = match to {
                    Some((name, _)) => format!("Copied {} to {name}.", commits_of(commits.len())),
                    None => format!("Copied {}.", commits_of(commits.len())),
                };
                match or_replace(git.cherry_pick(commits, to, control).await, carry)? {
                    Ok(answer) => joined(answer, words),
                    Err(ask) => Ok(Outcome::Ask(ask)),
                }
            }
            Command::Merge { other, seen, kind } => {
                let into = self.branch().map(|name| format!(" into {name}")).unwrap_or_default();
                joined(git.merge(other, seen, *kind, true, control).await?, format!("Merged {}{into}.", short(other)))
            }
            Command::Rebase(onto) => joined(git.rebase(onto, control).await?, "The branch was rebased."),
            Command::Revert(commits) => joined(git.revert(commits, control).await?, format!("Reverted {}.", commits_of(commits.len()))),
            Command::Rewrite { base, seen, steps, message } => {
                joined(git.rewrite(base.as_ref(), seen, steps, message.as_ref(), control).await?, "The commits were rewritten.")
            }
            Command::Reset { to, seen, kind } => {
                said(format!("The branch is at {} now.", to.short()), Some(git.reset(to, seen, *kind, control).await?))
            }
            Command::SolveWith(file, side) => git.solve_with(file, *side, control).await.and_then(|_| done()),
            Command::MarkSolved { files, anyway } => solved(git.mark_solved(files, *anyway, control).await),
            Command::GoOn { message, without_hooks } => {
                joined(git.go_on(message.as_deref(), !without_hooks, control).await?, "It is done.")
            }
            Command::Skip => joined(git.skip(control).await?, "It is done."),
            // What was solved is kept, but there is no way back in one step, so none is offered.
            Command::GiveUp => git.give_up(control).await.and_then(|_| said("It was given up. Everything is as before.", None)),
            Command::CreateTag { name, at, message } => git.create_tag(name, at, message.as_deref(), control).await.and_then(|()| done()),
            Command::DeleteTag(name, remote) => {
                said(format!("Deleted the tag {name}."), Some(git.delete_tag(name, remote.as_ref(), control).await?))
            }
            Command::TakeBack(number) => said("It was taken back.", git.take_back(*number, control).await?),
            Command::Fetch(only) => self.fetch(only.as_ref(), git, control).await,
            Command::Pull(how) => {
                let pulled = git.pull(*how, control).await?;
                self.was_fetched();
                match pulled {
                    Pulled::Joined(answer) => joined(answer, "Pulled."),
                    Pulled::Diverged { ahead, behind } => Ok(Outcome::Ask(Ask::Diverged { ahead, behind })),
                }
            }
            Command::Push { without_hooks } => {
                let push = self.push_of(None, !without_hooks)?;
                git.push(&push, control).await?;
                said(format!("Pushed to {}.", push.remote), None)
            }
            Command::ForcePush(seen) => {
                let push = self.push_of(Some(Lease::At(seen.clone())), true)?;
                // The commits it replaced are kept and can be looked at, but not put back there in one step.
                git.push(&push, control).await?;
                said(format!("Pushed to {}.", push.remote), None)
            }
            Command::Publish(remote) => {
                let branch = self.branch().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
                let words = format!("Published {branch}.");
                git.push(&push(remote, Some((branch.clone(), branch)), true, Vec::new()), control).await?;
                said(words, None)
            }
            Command::PushTags(remote, tags) => {
                git.push(&push(remote, None, false, tags.clone()), control).await?;
                said(format!("Pushed {} to {remote}.", if tags.len() == 1 { "the tag" } else { "the tags" }), None)
            }
            Command::AddWorktree(folder, checkout) => git.add_worktree(folder, checkout, control).await.and_then(|()| done()),
            Command::RemoveWorktree { folder, told, for_good } => {
                let bin = Bin::new(&self.0.core.parts.trash);
                match git.remove_worktree(folder, *told, bin.gone(*for_good), control).await? {
                    // What was staged is kept; the folder itself is taken back from the trash, by hand.
                    Removed::Done(_) => {
                        Ok(Outcome::Done(Done { words: "The worktree was deleted.".into(), undo: None, notes: bin.notes() }))
                    }
                    Removed::NoTrash => Ok(Outcome::Ask(Ask::NoTrashForWorktree)),
                    Removed::Locked(why) => Ok(Outcome::Ask(Ask::WorktreeLocked(why))),
                }
            }
            Command::MoveWorktree { from, to } => git.move_worktree(from, to, control).await.and_then(|()| done()),
            Command::LockWorktree(folder, reason) => git.lock_worktree(folder, reason.as_deref(), control).await.and_then(|()| done()),
            Command::PruneWorktrees => git.prune_worktrees(control).await.and_then(|_| done()),
            Command::AddRemote(name, address) => {
                git.add_remote(name, address, control).await?;
                self.names_a_folder(address.transport());
                done()
            }
            Command::ChangeRemote(name, address) => {
                git.change_remote(name, address, control).await?;
                self.names_a_folder(address.transport());
                done()
            }
            Command::RemoveRemote(name) => said(format!("Removed {name}."), Some(git.remove_remote(name, control).await?)),
            Command::Ignore(what) => git.ignore(what, control).await.and_then(|()| done()),
            Command::Set(key, value) => git.set_setting(key, value.as_deref(), control).await.and_then(|()| done()),
            Command::UpdateSubmodules => git.update_submodules(control).await.and_then(|()| done()),
            Command::PullLargeFiles => git.pull_large_files(control).await.and_then(|()| done()),
            Command::TrackLargeFiles(what) => git.track_large_files(what, control).await.and_then(|()| done()),
            Command::RemoveLock(lock) => git.remove_lock(lock, control).await.and_then(|()| done()),
        }
    }

    async fn commit(&self, text: &CommitText, options: &CommitOptions, git: &Repository, control: &Control) -> Result<Outcome, Failure> {
        let (status, selection) = {
            let now = lock(&self.0.now);
            (now.status.clone().ok_or_else(changed_meanwhile)?, Arc::clone(&now.selection))
        };
        let request = CommitRequest {
            text: text.clone(),
            files: selection.picked(&status),
            seen: status.head.commit().cloned(),
            amend: options.amend,
            sign_off: options.sign_off,
            hooks: !options.without_hooks,
            empty: options.empty,
        };
        let committed = git.commit(&request, control).await?;
        self.keep_draft(Draft::new("", "", Vec::new()));
        let behind = "The commit is there, but Git could not note it in its index: its files may look changed until they are taken out of the index.";
        let notes = committed.index_behind.map(|failure| note(behind, Some(failure))).into_iter().collect();
        Ok(Outcome::Done(Done { words: String::new(), undo: Some(committed.undo), notes }))
    }

    async fn switch(&self, to: &Switch, carry: Option<Carry>, git: &Repository, control: &Control) -> Result<Outcome, Failure> {
        let carry = match (carry, self.0.core.parts.store.settings().prompts.changes_on_switch) {
            (Some(carry), _) => carry,
            (None, OnSwitch::Bring) => Carry::Bring,
            (None, OnSwitch::Leave) => Carry::Stash { replace: false },
            (None, OnSwitch::Ask) if git.status(1).await?.status.is_clean() => Carry::Bring,
            (None, OnSwitch::Ask) => return Ok(Outcome::Ask(Ask::Changes)),
        };
        match or_replace(git.switch(to, carry, control).await, carry)? {
            Ok(switched) => self.switched(switched),
            Err(ask) => Ok(Outcome::Ask(ask)),
        }
    }

    fn switched(&self, switched: Switched) -> Result<Outcome, Failure> {
        if let Head::Branch(name, _) = &switched.head {
            self.0.core.change_saved(self.0.id, |saved| saved.use_branch(name.clone()));
        }
        let words = if switched.stash.is_some() { "Your changes are put aside on the branch you left." } else { "" };
        let text = "The changes that were put aside before are still there beside the new ones.";
        let notes = switched.not_replaced.map(|failure| note(text, Some(failure))).into_iter().collect();
        Ok(Outcome::Done(Done { words: words.into(), undo: None, notes }))
    }

    async fn fetch(&self, only: Option<&RemoteName>, git: &Repository, control: &Control) -> Result<Outcome, Failure> {
        let fetched = git.fetch(only, true, control).await?;
        let all = fetched.len();
        let mut failed: Vec<_> = fetched.into_iter().filter_map(|one| Some((one.remote, one.failure?))).collect();
        if all > 0 && failed.len() == all {
            return Err(failed.remove(0).1);
        }
        self.was_fetched();
        let notes = failed.into_iter().map(|(remote, failure)| note(format!("{remote} was not fetched."), Some(failure))).collect();
        Ok(Outcome::Done(Done { notes, ..Done::default() }))
    }

    fn was_fetched(&self) {
        self.0.core.change_saved(self.0.id, |saved| saved.fetched = Some(Moment::now()));
    }

    /// The user named a folder of this computer themselves.
    fn names_a_folder(&self, transport: Transport) {
        if transport == Transport::Local {
            lock(&self.0.core.folders).insert(self.0.id);
        }
    }

    fn push_of(&self, force: Option<Lease>, hooks: bool) -> Result<Push, Failure> {
        let status = self.status().ok_or_else(changed_meanwhile)?;
        let missing = || Failure::new(FailureKind::NotFound);
        let (branch, upstream) = status.head.branch().zip(status.upstream.as_ref()).ok_or_else(missing)?;
        let there = (branch.clone(), upstream.branch.clone());
        Ok(Push { force, hooks, ..push(&upstream.remote, Some(there), false, Vec::new()) })
    }

    pub(crate) fn branch(&self) -> Option<BranchName> {
        self.status()?.head.branch().cloned()
    }

    /// The changes of these files as the window shows them.
    fn changes_of(&self, files: &[RepoPath]) -> Result<Vec<Change>, Failure> {
        let status: Arc<Status> = self.status().ok_or_else(changed_meanwhile)?;
        let wanted: std::collections::HashSet<_> = files.iter().collect();
        let found: Vec<_> = status.changes.iter().filter(|change| wanted.contains(&change.path)).cloned().collect();
        if found.len() == wanted.len() { Ok(found) } else { Err(changed_meanwhile()) }
    }
}

fn push(remote: &RemoteName, branch: Option<(BranchName, BranchName)>, follow: bool, tags: Vec<TagName>) -> Push {
    Push { remote: remote.clone(), branch, follow, tags, force: None, hooks: true }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn path(name: &str) -> RepoPath {
        RepoPath::new(name).unwrap()
    }

    fn bin() -> Bin {
        let trash: Trash = Arc::new(|_| Box::pin(async { asya_for_git_system::trash::Outcome::default() }));
        Bin::new(&trash)
    }

    #[test]
    fn a_stash_in_the_way_is_a_question_only_where_it_was_not_answered() {
        let exists = || Err::<(), _>(Failure::new(FailureKind::Exists("main".into())));
        assert_eq!(or_replace(exists(), Carry::Stash { replace: false }), Ok(Err(Ask::ReplaceStash)));
        assert!(or_replace(exists(), Carry::Bring).is_err());
        assert!(or_replace(exists(), Carry::Stash { replace: true }).is_err());
    }

    #[test]
    fn without_a_trash_the_user_is_asked_and_what_stayed_is_told() {
        let answer = Discarded { no_trash: vec![path("a")], ..Discarded::default() };
        assert_eq!(discarded(answer, &bin()), Ok(Outcome::Ask(Ask::NoTrash(vec![path("a")]))));
        let answer = Discarded { no_trash: vec![path("a")], blocked: vec![path("b")], cancelled: true, ..Discarded::default() };
        let Ok(Outcome::Done(done)) = discarded(answer, &bin()) else { panic!("something was done") };
        assert_eq!(done.notes.len(), 3);
    }

    #[test]
    fn what_the_system_deleted_for_good_is_told() {
        let bin = bin();
        lock(&bin.deleted).push("/boats/a".into());
        let Ok(Outcome::Done(done)) = discarded(Discarded::default(), &bin) else { panic!("it is done") };
        assert!(done.notes[0].text.contains("for good"));
    }

    #[test]
    fn what_is_not_solved_yet_is_a_question() {
        let marks = Ok(Solved { marks: vec![path("a")] });
        assert_eq!(solved(marks), Ok(Outcome::Ask(Ask::Marks(vec![path("a")]))));
        let submodule = Err(Failure::new(FailureKind::Conflicts(vec![path("keel")])));
        assert_eq!(solved(submodule), Ok(Outcome::Ask(Ask::ChooseSide(vec![path("keel")]))));
        assert_eq!(solved(Ok(Solved::default())), done());
    }

    #[test]
    fn what_stopped_is_no_success() {
        let stopped = Joined::Stopped { conflicts: vec![path("a")], why: None };
        assert_eq!(joined(stopped, "Merged."), Ok(Outcome::Ask(Ask::Solve { conflicts: vec![path("a")], why: None })));
        let Ok(Outcome::Done(done)) = joined(Joined::UpToDate, "Merged.") else { panic!("nothing to decide") };
        assert_eq!((done.undo, done.words.as_str()), (None, "Everything is up to date."));
    }
}
