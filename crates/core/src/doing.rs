//! What each command does with the engine, and how its answer is told: done, or something for the user to decide.

use std::{
    collections::HashSet,
    path::PathBuf,
    sync::{Arc, Mutex},
};

use asya_for_git_git::{
    Carry, CommitRequest, Control, Discarded, Gone, Joined, Lease, Picked, Pulled, Push, Removed, Repository, Solved, Switch, Switched,
    Takes, ToTrash, Trashed, Undo, UndoState,
};
use asya_for_git_model::{
    BranchName, Change, CommitText, Failure, FailureKind, Head, OperationKind, Person, RemoteAddress, RemoteName, RepoPath, Status,
    TagName, Transport,
};
use asya_for_git_store::{Draft, Moment, OnSwitch};

use crate::{
    Ask, Command, CommitOptions, Done, Note, Outcome, Repo, Seen, Trash, Waiting,
    command::{commits_of, files_of, short},
    lock,
    questions::compared,
    reaching::Line,
    selection::Selection,
};

/// Nothing but done: it is seen anyway.
#[allow(clippy::unnecessary_wraps, reason = "it is the last word of an arm, and all of those give this")]
fn done() -> Result<Outcome, Failure> {
    Ok(Outcome::Done(Done::default()))
}

#[allow(clippy::unnecessary_wraps, reason = "it is the last word of an arm, and all of those give this")]
fn said(words: impl Into<String>, undo: Option<u64>) -> Result<Outcome, Failure> {
    Ok(Outcome::Done(Done { words: words.into(), undo, ..Done::default() }))
}

/// The engine keeps what was there, but can't put it back in one step.
#[allow(clippy::unnecessary_wraps, reason = "it is the last word of an arm, and all of those give this")]
fn only_kept(words: impl Into<String>, kept: Option<u64>) -> Result<Outcome, Failure> {
    Ok(Outcome::Done(Done { words: words.into(), kept, ..Done::default() }))
}

/// Whether what is taken back checked out other commits. Of a commit that is undone the changes stay, and where a submodule stands is one of them.
const fn moved_submodules(takes: Takes) -> bool {
    matches!(
        takes,
        Takes::Merge | Takes::SquashMerge | Takes::Pull | Takes::Rebase | Takes::Rewrite | Takes::CherryPick | Takes::Revert | Takes::Reset
    )
}

/// Conflicts that were solved one after the other have one number. The one that was solved last is back, and the same number is good for those before it.
async fn taken_back(git: &Repository, number: u64, control: &Control) -> Result<Outcome, Failure> {
    let undo = git.take_back(number, control).await?;
    let is_older = |undo: &Undo| undo.number == number && undo.takes == Takes::Solve && undo.state == UndoState::Ready;
    // It was taken back, whatever this answers. The list of what can be taken back shows the others too.
    if undo.is_none() && git.undos().await.is_ok_and(|undos| undos.iter().any(is_older)) {
        return said("The conflict is back. What was solved before it can be taken back too.", Some(number));
    }
    said("It was taken back.", undo)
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

/// Repositories among the files of this one, which are never deleted for good.
fn own_repositories<T: ToString>(them: &[T]) -> String {
    let names = them.iter().map(T::to_string).collect::<Vec<_>>().join(", ");
    if them.len() == 1 {
        format!(
            "{names} is a repository of its own, or has one in it. Its commits may be nowhere else, and there is no trash for it here. Delete it by hand if you don't need it."
        )
    } else {
        format!(
            "{names} are repositories of their own, or have one in them. Their commits may be nowhere else, and there is no trash for them here. Delete them by hand if you don't need them."
        )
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

/// What is over when it went on to its end.
fn ended_words(waiting: &Waiting) -> String {
    let branch = waiting.operation.branch.as_ref().or(waiting.branch.as_ref());
    match waiting.operation.kind {
        OperationKind::Merge | OperationKind::Squash => branch.map_or_else(|| "Merged.".to_owned(), |name| format!("Merged into {name}.")),
        OperationKind::Rebase => branch.map_or_else(|| "The rebase is finished.".to_owned(), |name| format!("{name} was rebased.")),
        OperationKind::CherryPick => "The cherry-pick is finished.".to_owned(),
        OperationKind::Revert => "The revert is finished.".to_owned(),
        // We drive neither.
        OperationKind::Bisect | OperationKind::ApplyMail => "It is finished.".to_owned(),
    }
}

/// A stash was to be made where there is one already. `again` is the same with the user's word that it may be replaced.
fn or_replace<T>(answer: Result<T, Failure>, carry: Carry, again: impl FnOnce(Carry) -> Command) -> Result<Result<T, Ask>, Failure> {
    match answer {
        Ok(done) => Ok(Ok(done)),
        Err(failure) if carry == (Carry::Stash { replace: false }) && matches!(failure.kind, FailureKind::Exists(_)) => {
            Ok(Err(Ask::ReplaceStash(Box::new(again(Carry::Stash { replace: true })))))
        }
        Err(failure) => Err(failure),
    }
}

/// Of so many files.
fn solved(answer: Solved, number: usize) -> Outcome {
    let Solved { marks, not_here, undo } = answer;
    let words =
        if undo.is_some() { format!("{} solved.", files_of(number.saturating_sub(marks.len() + not_here.len()))) } else { String::new() };
    let mut notes = Vec::new();
    // One question at a time: that about the marks goes first.
    let ask = if !marks.is_empty() {
        if !not_here.is_empty() {
            let names = not_here.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
            notes.push(note(format!("Nothing of these can be read from this disk, so one side has to be chosen: {names}."), None));
        }
        Some(Ask::Marks(marks))
    } else if !not_here.is_empty() {
        Some(Ask::ChooseSide(not_here))
    } else {
        None
    };
    match ask {
        Some(ask) if undo.is_none() && notes.is_empty() => Outcome::Ask(ask),
        ask => Outcome::Done(Done { words, undo, notes, ask, ..Done::default() }),
    }
}

/// The files are given to Git LFS, and what it starts was not remembered as agreed to.
const LFS_NOT_READ: &str = "The new hooks of Git LFS could not be looked at, so you may be asked whether this repository may run them.";

/// What is said after files were given to Git LFS: of `others`, which are committed already, and of those that were chosen only by lines.
fn kept_large(files: &[RepoPath], others: &[RepoPath], by_lines: &[RepoPath]) -> Done {
    let words = match others.len() {
        0 => String::new(),
        1 => "1 other file in this repository matches too. It stays as it is until it is changed and committed again.".into(),
        count => format!("{count} other files in this repository match too. Each stays as it is until it is changed and committed again."),
    };
    // Git would put lines into the commit past the filter of Git LFS. So the file is out of the commit from the next look at it, and that has to be said.
    let halves: Vec<_> = by_lines.iter().filter(|path| files.contains(path) || others.contains(path)).map(ToString::to_string).collect();
    let text =
        || format!("Git LFS keeps files whole, and only lines of {} were chosen. Choose it again to commit all of it.", halves.join(", "));
    let notes = if halves.is_empty() { Vec::new() } else { vec![note(text(), None)] };
    Done { words, notes, ..Done::default() }
}

/// `then` is the command for those without a trash.
fn discarded(answer: Discarded, bin: &Bin, then: impl FnOnce(&[RepoPath]) -> Command) -> Outcome {
    let Discarded { went, undo, no_trash, repositories, blocked, cancelled, failure } = answer;
    let mut notes = bin.notes();
    if !repositories.is_empty() {
        notes.push(note(own_repositories(&repositories), None));
    }
    if !blocked.is_empty() {
        notes.push(note(format!("{} stayed deleted, because other files stand in their place.", files_of(blocked.len())), None));
    }
    if cancelled {
        notes.push(note("It was stopped. What is still listed was not discarded.", None));
    }
    if let Some(failure) = failure {
        notes.push(note("Not everything was discarded.", Some(failure)));
    }
    // What was staged is kept beforehand, also if nothing went then.
    let is_untouched = went.is_empty() && notes.is_empty();
    let ask = (!no_trash.is_empty()).then(|| Ask::NoTrash { then: Box::new(then(&no_trash)), files: no_trash });
    match ask {
        Some(ask) if is_untouched => Outcome::Ask(ask),
        ask => Outcome::Done(Done { undo, notes, ask, ..Done::default() }),
    }
}

/// What the user saw when they gave the command. Meanwhile others may have run.
pub(crate) struct Taken {
    status: Option<Arc<Status>>,
    selection: Arc<Selection>,
    draft: Option<Draft>,
}

impl Taken {
    pub(crate) fn status(&self) -> Option<&Status> {
        self.status.as_deref()
    }

    fn branch(&self) -> Option<&BranchName> {
        self.status()?.head.branch()
    }

    /// The files and lines that go into a commit.
    pub(crate) fn picks(&self) -> Option<Vec<Picked>> {
        Some(self.selection.picked(self.status()?))
    }

    /// The files of which only lines go in.
    fn files_by_lines(&self) -> Vec<RepoPath> {
        self.selection.by_lines().iter().map(|diff| diff.file().path.clone()).collect()
    }
}

/// The user looked at one branch, and the command would change another: somebody switched in between, or a command that was given before. Two branches can stand at the
/// same commit, so a commit that was seen does not say which one was meant.
async fn is_for_what_was_seen(git: &Repository, command: &Command, taken: &Taken) -> Result<(), Failure> {
    let pressed = if let Command::Commit(_, options) = command { options.seen.as_ref() } else { None };
    let wanted = match command {
        Command::PullInto(branch, _) => Some(branch),
        command if command.is_for_what_is_checked_out() => pressed.map_or_else(|| taken.branch(), Seen::branch),
        _ => return Ok(()),
    };
    let now = git.status(1).await?.status;
    // What waits was seen too.
    let waits_the_same = pressed.is_none_or(|pressed| pressed.operation() == now.operation.as_ref());
    if waits_the_same && now.head.branch() == wanted { Ok(()) } else { Err(changed_meanwhile()) }
}

/// Whether the draft is the message that was sent. The box can store it a moment after the button was pressed.
fn says_the_same(draft: &Draft, text: &CommitText) -> bool {
    let people = text.co_authors.iter().map(|person| format!("{} <{}>", person.name, person.email));
    draft.summary.trim() == text.summary.trim()
        && draft.description.trim() == text.description.trim()
        && draft.co_authors.iter().map(|person| person.trim().to_owned()).eq(people)
}

/// The same for what waits, whose message is sent as it is.
fn is_message(draft: &Draft, message: &str) -> bool {
    let person = |typed: &String| {
        let (name, email) = typed.trim().strip_suffix('>')?.split_once('<')?;
        Some(Person { name: name.trim().to_owned(), email: email.trim().to_owned() })
    };
    // Somebody who can't be read was not sent.
    let Some(co_authors) = draft.co_authors.iter().map(person).collect::<Option<Vec<_>>>() else { return false };
    let text = CommitText { summary: draft.summary.clone(), description: draft.description.clone(), co_authors };
    text.message().trim() == message.trim()
}

impl Repo {
    /// What is seen now, for a command that is given now.
    pub(crate) fn taken(&self) -> Taken {
        let draft = self.draft();
        let now = lock(&self.0.now);
        Taken { status: now.status.clone(), selection: Arc::clone(&now.selection), draft }
    }

    /// Does it, and takes the submodules along that stood at their commits.
    pub(crate) async fn perform_whole(
        &self,
        command: &Command,
        taken: &Taken,
        line: &Line,
        git: &Repository,
        control: &Control,
    ) -> Result<Outcome, Failure> {
        let moves = match command {
            Command::TakeBack(number) => git.undos().await?.iter().any(|undo| undo.number == *number && moved_submodules(undo.takes)),
            _ => command.moves_submodules(),
        };
        if !moves {
            return self.perform(command, taken, line, git, control).await;
        }
        let settled = git.settled_submodules().await?;
        let mut outcome = self.perform(command, taken, line, git, control).await;
        // Also if it failed: a part of it can be done.
        let stay = git.submodules_follow(settled, control).await;
        if let Ok(Outcome::Done(done)) = &mut outcome {
            match stay {
                Ok(stay) => done.notes.extend(
                    stay.into_iter().map(|(path, failure)| note(format!("The submodule {path} stays at its old commit."), Some(failure))),
                ),
                Err(failure) => done.notes.push(note("The submodules stay at their old commits.", Some(failure))),
            }
        }
        outcome
    }

    #[allow(clippy::too_many_lines, reason = "one arm for each command, and none can be forgotten")]
    async fn perform(
        &self,
        command: &Command,
        taken: &Taken,
        line: &Line,
        git: &Repository,
        control: &Control,
    ) -> Result<Outcome, Failure> {
        is_for_what_was_seen(git, command, taken).await?;
        match command {
            Command::Commit(text, options) => self.commit(text, options, taken, git, control).await,
            Command::UndoCommit(seen) => {
                let message = git.commits(std::slice::from_ref(seen)).await?.pop();
                let undo = git.undo_commit(taken.branch(), seen, control).await?;
                if let Some(commit) = message
                    && self.draft().is_none_or(|draft| draft.is_empty())
                {
                    let people = commit.co_authors.iter().map(|person| format!("{} <{}>", person.name, person.email)).collect();
                    self.keep_draft(Draft::new(commit.summary, commit.body, people));
                }
                said("The commit was undone. Its changes are still here.", Some(undo))
            }
            Command::Discard(files) => {
                let changes = changes_of(taken.status.as_deref(), files)?;
                let bin = Bin::new(&self.0.core.parts.trash);
                let mut answer = git.discard(&changes, bin.gone(false), control).await?;
                if answer.no_trash.is_empty() {
                    return Ok(discarded(answer, &bin, |_| command.clone()));
                }
                let left: Vec<_> = changes.into_iter().filter(|change| answer.no_trash.contains(&change.path)).collect();
                match git.look_before_discard(&left).await {
                    Ok(seen) => Ok(discarded(answer, &bin, |_| Command::DiscardForGood(seen))),
                    Err(failure) if answer.went.is_empty() && answer.blocked.is_empty() => Err(failure),
                    // Without knowing what they are nobody can agree to lose them. What was done is told.
                    Err(failure) => {
                        answer.no_trash.clear();
                        answer.failure = answer.failure.or(Some(failure));
                        Ok(discarded(answer, &bin, |_| command.clone()))
                    }
                }
            }
            Command::DiscardForGood(seen) => {
                let answer = git.discard_for_good(seen, control).await?;
                Ok(discarded(answer, &Bin::new(&self.0.core.parts.trash), |_| command.clone()))
            }
            Command::DiscardLines { diff, lines, for_good } => {
                let bin = Bin::new(&self.0.core.parts.trash);
                let answer = git.discard_lines(diff, lines, bin.gone(*for_good), control).await?;
                // The diff itself says what the file was.
                Ok(discarded(answer, &bin, |_| Command::DiscardLines { diff: Arc::clone(diff), lines: lines.clone(), for_good: true }))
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
                    // The branch is there, so only the rest is left to be done.
                    Ok(Outcome::Ask(ask)) => {
                        Ok(Outcome::Done(Done { words: format!("Created {name}."), ask: Some(ask), ..Done::default() }))
                    }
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
                let again = |carry| Command::CheckOutPullRequest(request.clone(), carry);
                match or_replace(git.check_out_pull_request(request, *carry, control).await, *carry, again)? {
                    Ok(switched) => self.switched(switched),
                    Err(ask) => Ok(Outcome::Ask(ask)),
                }
            }
            Command::Stash { replace } => {
                let again = |_| Command::Stash { replace: true };
                match or_replace(git.stash(*replace, control).await, Carry::Stash { replace: *replace }, again)? {
                    Ok(_) => said("Your changes are put aside.", None),
                    Err(ask) => Ok(Outcome::Ask(ask)),
                }
            }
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
                    Some((name, _)) => format!("Cherry-picked {} to {name}.", commits_of(commits.len())),
                    None => format!("Cherry-picked {}.", commits_of(commits.len())),
                };
                let again = |carry| Command::CherryPick(commits.clone(), onto.as_ref().map(|(name, _)| (name.clone(), carry)));
                match or_replace(git.cherry_pick(commits, to, control).await, carry, again)? {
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
            Command::SolveWith(file, side) => said(format!("{file} solved."), Some(git.solve_with(file, *side, control).await?)),
            Command::MarkSolved { files, anyway } => Ok(solved(git.mark_solved(files, *anyway, control).await?, files.len())),
            Command::GoOn { waiting, message, without_hooks } => {
                still_waits(git, waiting).await?;
                let ended = git.go_on(message.as_deref(), !without_hooks, control).await?;
                if let Some(message) = message {
                    self.forget_message(message, waiting, git).await;
                }
                joined(ended, ended_words(waiting))
            }
            Command::Skip(waiting) => {
                still_waits(git, waiting).await?;
                joined(git.skip(control).await?, ended_words(waiting))
            }
            // What was solved is kept, but there is no way back in one step, so none is offered.
            Command::GiveUp(waiting) => {
                still_waits(git, waiting).await?;
                only_kept("It was given up. Everything is as before.", git.give_up(control).await?)
            }
            Command::CreateTag { name, at, message } => git.create_tag(name, at, message.as_deref(), control).await.and_then(|()| done()),
            Command::DeleteTag(name, remote) => {
                said(format!("Deleted the tag {name}."), Some(git.delete_tag(name, remote.as_ref(), control).await?))
            }
            Command::TakeBack(number) => taken_back(git, *number, control).await,
            Command::Fetch(only) => self.fetch(only.as_ref(), git, line).await,
            Command::Pull(_) | Command::PullInto(..) => {
                let how = match command {
                    Command::PullInto(_, how) => Some(*how),
                    Command::Pull(how) => *how,
                    _ => None,
                };
                let pulled = git.pull(how, control).await?;
                self.was_fetched();
                match pulled {
                    Pulled::Joined(answer) => joined(answer, "Pulled."),
                    Pulled::Diverged { ahead, behind } => {
                        let branch = match command {
                            Command::PullInto(branch, _) => Some(branch),
                            _ => taken.branch(),
                        };
                        Ok(Outcome::Ask(Ask::Diverged { branch: branch.cloned().ok_or_else(changed_meanwhile)?, ahead, behind }))
                    }
                }
            }
            Command::Push { branch, without_hooks } => {
                let push = push_of(git, branch, None, !without_hooks).await?;
                git.push(&push, control).await?;
                said(format!("Pushed to {}.", push.remote), None)
            }
            Command::ForcePush { branch, seen } => {
                let push = push_of(git, branch, Some(Lease::At(seen.clone())), true).await?;
                // The commits it replaced can be looked at, but not put back there in one step.
                let kept = git.push(&push, control).await?;
                only_kept(format!("Pushed to {}.", push.remote), kept)
            }
            Command::Publish(remote, branch) => {
                if git.status(1).await?.status.head.branch() != Some(branch) {
                    return Err(changed_meanwhile());
                }
                let words = format!("Published {branch}.");
                git.push(&push(remote, Some((branch.clone(), branch.clone())), true, Vec::new()), control).await?;
                said(words, None)
            }
            Command::PushTags { remote, tags, hooks } => {
                git.push(&Push { hooks: *hooks, ..push(remote, None, false, tags.clone()) }, control).await?;
                said(format!("Pushed {} to {remote}.", if tags.len() == 1 { "the tag" } else { "the tags" }), None)
            }
            Command::AddWorktree(folder, checkout) => git.add_worktree(folder, checkout, control).await.and_then(|()| done()),
            Command::RemoveWorktree { folder, told, for_good } => {
                let bin = Bin::new(&self.0.core.parts.trash);
                match git.remove_worktree(folder, *told, bin.gone(*for_good), control).await? {
                    // What was staged is kept; the folder itself is taken back from the trash, by hand.
                    Removed::Done(kept) => Ok(Outcome::Done(Done {
                        words: "The worktree was deleted.".into(),
                        kept: Some(kept),
                        notes: bin.notes(),
                        ..Done::default()
                    })),
                    Removed::NoTrash => Ok(Outcome::Ask(Ask::NoTrashForWorktree)),
                    Removed::Repositories(folders) => {
                        let names: Vec<_> = folders.iter().map(|folder| folder.display()).collect();
                        Err(Failure::with_details(FailureKind::Unknown, own_repositories(&names)))
                    }
                    Removed::Locked(why) => Ok(Outcome::Ask(Ask::WorktreeLocked(why))),
                }
            }
            Command::MoveWorktree { from, to } => git.move_worktree(from, to, control).await.and_then(|()| done()),
            Command::LockWorktree(folder, reason) => git.lock_worktree(folder, reason.as_deref(), control).await.and_then(|()| done()),
            Command::PruneWorktrees => only_kept("", git.prune_worktrees(control).await?),
            Command::AddRemote(name, address) => {
                git.add_remote(name, address, control).await?;
                self.note_folders(git, address.transport() == Transport::Local).await;
                done()
            }
            Command::ChangeRemote(name, address) => {
                git.change_remote(name, address, control).await?;
                self.note_folders(git, address.transport() == Transport::Local).await;
                done()
            }
            Command::RemoveRemote(name) => {
                let undo = git.remove_remote(name, control).await?;
                self.note_folders(git, false).await;
                said(format!("Removed {name}."), Some(undo))
            }
            Command::Ignore(what) => git.ignore(what, control).await.and_then(|()| done()),
            Command::Set(key, value) => git.set_setting(key, value.as_deref(), control).await.and_then(|()| done()),
            Command::UpdateSubmodules => git.update_submodules(control).await.and_then(|()| done()),
            Command::PullLargeFiles => {
                git.pull_large_files(control).await?;
                let mut done = Done::default();
                self.agree_to_lfs(git, &mut done).await;
                Ok(Outcome::Done(done))
            }
            Command::BringContents(compared, file) => git.bring_contents(compared, file, control).await.and_then(|()| done()),
            Command::TrackLargeFiles { what, files } => {
                let others = git.track_large_files(what, files, control).await?;
                let mut done = kept_large(files, &others, &taken.files_by_lines());
                self.agree_to_lfs(git, &mut done).await;
                Ok(Outcome::Done(done))
            }
            Command::RemoveLock(lock) => git.remove_lock(lock, control).await.and_then(|()| done()),
        }
    }

    async fn commit(
        &self,
        text: &CommitText,
        options: &CommitOptions,
        taken: &Taken,
        git: &Repository,
        control: &Control,
    ) -> Result<Outcome, Failure> {
        let (on, seen, files, looked) = if let Some(seen) = &options.seen {
            (seen.branch(), seen.head(), seen.picks().to_vec(), Some(seen.looked().clone()))
        } else {
            let head = &taken.status().ok_or_else(changed_meanwhile)?.head;
            (head.branch(), head.commit(), taken.picks().ok_or_else(changed_meanwhile)?, None)
        };
        if options.amend.is_some() && options.amend.as_ref() != seen {
            return Err(changed_meanwhile());
        }
        let request = CommitRequest {
            text: text.clone(),
            files,
            looked,
            on: on.cloned(),
            seen: seen.cloned(),
            amend: options.amend.is_some(),
            sign_off: options.sign_off,
            hooks: !options.without_hooks,
            empty: options.empty,
        };
        let committed = git.commit(&request, control).await?;
        // The draft is that of the next commit, and so is what was typed while this one ran.
        let now = self.draft();
        if options.amend.is_none() && (now == taken.draft || now.is_some_and(|now| says_the_same(&now, text))) {
            self.keep_draft(Draft::new("", "", Vec::new()));
        }
        let behind = "The commit is there, but Git could not note it in its index: its files may look changed until they are taken out of the index.";
        let notes = committed.index_behind.map(|failure| note(behind, Some(failure))).into_iter().collect();
        Ok(Outcome::Done(Done { undo: Some(committed.undo), notes, ..Done::default() }))
    }

    /// After what waited went on: its message is no draft any more once a commit has it. It may have stopped again before that, and a rebase takes no message.
    async fn forget_message(&self, message: &str, waited: &Waiting, git: &Repository) {
        let is_made = waited.operation.kind != OperationKind::Rebase
            && git.status(1).await.is_ok_and(|found| found.status.head.commit() != waited.head.as_ref());
        if is_made && self.draft().is_some_and(|now| is_message(&now, message)) {
            self.keep_draft(Draft::new("", "", Vec::new()));
        }
    }

    async fn switch(&self, to: &Switch, carry: Option<Carry>, git: &Repository, control: &Control) -> Result<Outcome, Failure> {
        let carry = match (carry, self.0.core.parts.store.settings().prompts.changes_on_switch) {
            (Some(carry), _) => carry,
            (None, OnSwitch::Bring) => Carry::Bring,
            (None, OnSwitch::Leave) => Carry::Stash { replace: false },
            (None, OnSwitch::Ask) if git.status(1).await?.status.is_clean() => Carry::Bring,
            (None, OnSwitch::Ask) => return Ok(Outcome::Ask(Ask::Changes)),
        };
        let again = |carry| Command::Switch { to: to.clone(), carry: Some(carry) };
        match or_replace(git.switch(to, carry, control).await, carry, again)? {
            Ok(switched) => self.switched(switched),
            Err(ask) => Ok(Outcome::Ask(ask)),
        }
    }

    #[allow(clippy::unnecessary_wraps, reason = "it is the last word of an arm, and all of those give this")]
    fn switched(&self, switched: Switched) -> Result<Outcome, Failure> {
        if let Head::Branch(name, _) = &switched.head {
            self.0.core.change_saved(self.0.id, |saved| saved.use_branch(name.clone()));
        }
        let words = if switched.stash.is_some() { "Your changes are put aside on the branch you left." } else { "" };
        let text = "The changes that were put aside before are still there beside the new ones.";
        let notes = switched.not_replaced.map(|failure| note(text, Some(failure))).into_iter().collect();
        Ok(Outcome::Done(Done { words: words.into(), notes, ..Done::default() }))
    }

    async fn fetch(&self, only: Option<&RemoteName>, git: &Repository, line: &Line) -> Result<Outcome, Failure> {
        let remotes: Vec<_> = git.remotes().await?.into_iter().filter(|remote| only.is_none_or(|only| remote.name == *only)).collect();
        let mut failed = Vec::new();
        for remote in &remotes {
            let addresses: Vec<_> = remote.fetch.iter().cloned().collect();
            let (control, attended) = line.to(self, addresses.clone(), true)?;
            let fetched = git.fetch(Some(&remote.name), true, &control).await;
            if let Some(attended) = attended {
                // In the background nobody waits for its last words: they can take as long as the network does. What is renewed goes on by itself.
                tokio::select! {
                    biased;
                    () = line.stop.cancelled(), if !line.asks => {}
                    () = attended.finish() => {}
                }
            }
            let fetched = fetched.map_err(|failure| compared(failure, &addresses))?;
            failed.extend(fetched.into_iter().filter_map(|one| Some((one.remote, compared(one.failure?, &addresses)))));
        }
        if !remotes.is_empty() && failed.len() == remotes.len() {
            return Err(failed.remove(0).1);
        }
        self.was_fetched();
        let notes = failed.into_iter().map(|(remote, failure)| note(format!("{remote} was not fetched."), Some(failure))).collect();
        Ok(Outcome::Done(Done { notes, ..Done::default() }))
    }

    fn was_fetched(&self) {
        self.0.core.change_saved(self.0.id, |saved| saved.fetched = Some(Moment::now()));
    }

    /// Whoever wants Git LFS wants the hooks that it just made, too.
    async fn agree_to_lfs(&self, git: &Repository, done: &mut Done) {
        match git.programs_with_lfs().await {
            Ok(Some(programs)) => {
                self.0.core.change_saved(self.0.id, |saved| saved.give_trust(programs.hash().to_owned(), Moment::now()));
            }
            Ok(None) => {}
            // All is done by now. The same question comes as for hooks that somebody else brought.
            Err(failure) => done.notes.push(note(LFS_NOT_READ, Some(failure))),
        }
    }

    /// Whether the user named a folder of this computer themselves, as long as there is one among the remotes.
    async fn note_folders(&self, git: &Repository, names_one: bool) {
        let is_folder = |address: &RemoteAddress| address.transport() == Transport::Local;
        let has_one =
            git.remotes().await.is_ok_and(|all| all.iter().flat_map(|remote| remote.fetch.iter().chain(&remote.push)).any(is_folder));
        self.0.core.change_saved(self.0.id, |saved| saved.folder_remotes = has_one && (saved.folder_remotes || names_one));
    }

    /// The branch that is checked out, for [`Command::Push`] and [`Command::Publish`].
    #[must_use]
    pub fn branch(&self) -> Option<BranchName> {
        self.status()?.head.branch().cloned()
    }

    /// What waits in the middle, for [`Command::GoOn`], [`Command::Skip`] and [`Command::GiveUp`].
    #[must_use]
    pub fn waiting(&self) -> Option<Waiting> {
        waiting_in(&*self.status()?)
    }
}

fn waiting_in(status: &Status) -> Option<Waiting> {
    Some(Waiting { operation: status.operation.clone()?, branch: status.head.branch().cloned(), head: status.head.commit().cloned() })
}

async fn still_waits(git: &Repository, seen: &Waiting) -> Result<(), Failure> {
    if waiting_in(&git.status(1).await?.status).as_ref() == Some(seen) { Ok(()) } else { Err(changed_meanwhile()) }
}

/// The changes of these files as the window showed them.
fn changes_of(status: Option<&Status>, files: &[RepoPath]) -> Result<Vec<Change>, Failure> {
    let status = status.ok_or_else(changed_meanwhile)?;
    let wanted: HashSet<_> = files.iter().collect();
    let found: Vec<_> = status.changes.iter().filter(|change| wanted.contains(&change.path)).cloned().collect();
    if found.len() == wanted.len() { Ok(found) } else { Err(changed_meanwhile()) }
}

/// Sending `branch`, if it is still checked out, to the one it follows.
async fn push_of(git: &Repository, branch: &BranchName, force: Option<Lease>, hooks: bool) -> Result<Push, Failure> {
    let status = git.status(1).await?.status;
    if status.head.branch() != Some(branch) {
        return Err(changed_meanwhile());
    }
    let upstream = status.upstream.ok_or_else(|| Failure::new(FailureKind::NotFound))?;
    let there = (branch.clone(), upstream.branch);
    Ok(Push { force, hooks, ..push(&upstream.remote, Some(there), false, Vec::new()) })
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

    fn then(files: &[RepoPath]) -> Command {
        Command::Unstage(files.to_vec())
    }

    #[test]
    fn a_stash_in_the_way_is_a_question_only_where_it_was_not_answered() {
        let exists = || Err::<(), _>(Failure::new(FailureKind::Exists("main".into())));
        let again = |carry| Command::Stash { replace: carry == (Carry::Stash { replace: true }) };
        let ask = Ask::ReplaceStash(Box::new(Command::Stash { replace: true }));
        assert_eq!(or_replace(exists(), Carry::Stash { replace: false }, again), Ok(Err(ask)));
        assert!(or_replace(exists(), Carry::Bring, again).is_err());
        assert!(or_replace(exists(), Carry::Stash { replace: true }, again).is_err());
    }

    #[test]
    fn without_a_trash_the_user_is_asked_and_what_was_done_is_told() {
        let ask = || Ask::NoTrash { files: vec![path("a")], then: Box::new(then(&[path("a")])) };
        let answer = || Discarded { no_trash: vec![path("a")], ..Discarded::default() };
        assert_eq!(discarded(answer(), &bin(), then), Outcome::Ask(ask()));
        assert_eq!(discarded(Discarded { undo: Some(7), ..answer() }, &bin(), then), Outcome::Ask(ask()));
        // Another file went: that can't be told as "nothing was changed".
        let more = Discarded { went: vec![path("b")], undo: Some(7), ..answer() };
        assert_eq!(discarded(more, &bin(), then), Outcome::Done(Done { undo: Some(7), ask: Some(ask()), ..Done::default() }));
        let stopped = Discarded { blocked: vec![path("b")], cancelled: true, ..answer() };
        let Outcome::Done(done) = discarded(stopped, &bin(), then) else { panic!("something was done") };
        assert_eq!((done.notes.len(), done.ask), (2, Some(ask())));
    }

    /// The user hears of it, and is not asked whether it may go.
    #[test]
    fn a_repository_among_the_files_is_told_and_not_asked_for() {
        let answer = Discarded { repositories: vec![path("b")], ..Discarded::default() };
        let Outcome::Done(done) = discarded(answer.clone(), &bin(), then) else { panic!("there is nothing to decide") };
        assert!(done.ask.is_none() && done.notes[0].text.starts_with("b is a repository of its own"), "{done:?}");
        let both = Discarded { no_trash: vec![path("a")], ..answer };
        let Outcome::Done(done) = discarded(both, &bin(), then) else { panic!("something has to be told") };
        assert_eq!((done.ask, done.notes.len()), (Some(Ask::NoTrash { files: vec![path("a")], then: Box::new(then(&[path("a")])) }), 1));
    }

    #[test]
    fn what_git_lfs_keeps_from_now_on_says_what_else_it_means() {
        let (bow, sail) = ([path("bow.psd")], [path("sail.psd"), path("keel.psd")]);
        assert_eq!(kept_large(&bow, &[], &[path("a.rs")]), Done::default());
        assert!(kept_large(&bow, &sail[..1], &[]).words.starts_with("1 other file "));
        let done = kept_large(&bow, &sail, &[path("a.rs"), path("bow.psd"), path("keel.psd")]);
        assert!(done.words.starts_with("2 other files "));
        assert!(matches!(done.notes.as_slice(), [note] if note.text.contains("lines of bow.psd, keel.psd were")), "{done:?}");
    }

    #[test]
    fn a_draft_that_was_sent_is_known_again() {
        let mara = asya_for_git_model::Person { name: "Mara".into(), email: "mara@boats.example".into() };
        let text = CommitText { summary: "Turn the lamp".into(), description: "It was dark.\n".into(), co_authors: vec![mara] };
        let draft = |summary: &str, people: &[&str]| {
            Draft::new(summary, "It was dark.", people.iter().map(|person| (*person).to_owned()).collect())
        };
        assert!(says_the_same(&draft("Turn the lamp", &["Mara <mara@boats.example>"]), &text));
        assert!(!says_the_same(&draft("Turn the lamp", &[]), &text));
        assert!(!says_the_same(&draft("Turn the lamps", &["Mara <mara@boats.example>"]), &text));
        let message = text.message();
        assert!(is_message(&draft(" Turn the lamp", &["Mara <mara@boats.example>"]), &message));
        for other in [draft("Turn the lamp", &[]), draft("Turn the lamp", &["Mara"]), draft("", &["Mara <mara@boats.example>"])] {
            assert!(!is_message(&other, &message));
        }
    }

    #[test]
    fn what_the_system_deleted_for_good_is_told() {
        let bin = bin();
        lock(&bin.deleted).push("/boats/a".into());
        let Outcome::Done(done) = discarded(Discarded::default(), &bin, then) else { panic!("it is done") };
        assert!(done.notes[0].text.contains("for good"));
    }

    #[test]
    fn what_is_not_solved_yet_is_a_question() {
        let marks = |undo| Solved { marks: vec![path("a")], undo, ..Solved::default() };
        assert_eq!(solved(marks(None), 1), Outcome::Ask(Ask::Marks(vec![path("a")])));
        // The others are solved and can be taken back, and these are still asked for.
        let some = Done { words: "1 file solved.".into(), undo: Some(7), ask: Some(Ask::Marks(vec![path("a")])), ..Done::default() };
        assert_eq!(solved(marks(Some(7)), 2), Outcome::Done(some));
        let keel = |undo| Solved { not_here: vec![path("keel")], undo, ..Solved::default() };
        let side = || Ask::ChooseSide(vec![path("keel")]);
        assert_eq!(solved(keel(None), 1), Outcome::Ask(side()));
        let some = Done { words: "1 file solved.".into(), undo: Some(7), ask: Some(side()), ..Done::default() };
        assert_eq!(solved(keel(Some(7)), 2), Outcome::Done(some));
        let Outcome::Done(both) = solved(Solved { marks: vec![path("a")], ..keel(None) }, 2) else { panic!("there is something to tell") };
        assert_eq!((both.ask, both.words.as_str()), (Some(Ask::Marks(vec![path("a")])), ""));
        assert!(both.notes[0].text.contains("keel"));
        assert_eq!(Ok(solved(Solved::default(), 0)), done());
    }

    #[test]
    fn what_stopped_is_no_success() {
        let stopped = Joined::Stopped { conflicts: vec![path("a")], why: None };
        assert_eq!(joined(stopped, "Merged."), Ok(Outcome::Ask(Ask::Solve { conflicts: vec![path("a")], why: None })));
        let Ok(Outcome::Done(done)) = joined(Joined::UpToDate, "Merged.") else { panic!("nothing to decide") };
        assert_eq!((done.undo, done.words.as_str()), (None, "Everything is up to date."));
    }
}
