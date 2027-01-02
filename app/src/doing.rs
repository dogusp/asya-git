//! Carrying out what changes the open repository, for every screen: [`run`] gives a command to the core and shows what came of it. Nothing that the
//! core answers is lost: its sentence becomes the banner with "Undo", its notes stand there too, its questions are asked ([`crate::questions`]), and a
//! failure is told with the ways out that can be gone from here.

use std::{
    path::PathBuf,
    sync::{Mutex, PoisonError},
    time::{Duration, SystemTime},
};

use asya_for_git_core::{Ask, Carry, Command, Done, Ignored, LockFile, Note, Outcome, Pull, Repo, Side, Switch};
use asya_for_git_model::{Failure, FailureKind, RepoPath, RepositoryId, WayOut};
use tokio_util::sync::CancellationToken;

use crate::{
    committing, desk,
    notices::{self, Act, Banner, Kind},
    open::{self, Spot},
    questions::{self, Question},
    running, shown, signing,
    system::TRASH,
    tags,
};

/// What runs, in the order in which it was asked for, so that the toolbar can stop it.
static STOPS: Mutex<Vec<(RepositoryId, CancellationToken)>> = Mutex::new(Vec::new());

/// How a command ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ended {
    Done,
    /// A question is asked, and the answer goes on from there.
    Asked,
    /// It is told already why.
    Failed,
}

/// Gives a command to the repository that is open.
pub fn run(command: Command) {
    if let Some(repo) = open::repo() {
        run_in(repo, command);
    }
}

/// Gives a command to this repository: the one that was open when the user was asked.
pub fn run_in(repo: Repo, command: Command) {
    run_all(repo, vec![command], |_| {});
}

/// The same, and says at the end whether it was done. `ended` is called on a thread of Tokio's.
pub fn run_then(repo: Repo, command: Command, ended: impl FnOnce(bool) + Send + 'static) {
    run_all(repo, vec![command], ended);
}

/// One after the other, until one is not done. Each may ask; its answer goes on with that one alone.
pub(crate) fn run_all(repo: Repo, commands: Vec<Command>, ended: impl FnOnce(bool) + Send + 'static) {
    run_each(repo, commands, false, |how| ended(how == Ended::Done));
}

/// The same for a dialog, which learns how it ended and can stop it with what it gets: that ends these commands and no others. `stays` says that the
/// dialog is still there if it fails, with what was typed. Then its own button tries again: from anywhere else nobody would close it afterwards.
pub(crate) fn run_each(
    repo: Repo,
    commands: Vec<Command>,
    stays: bool,
    ended: impl FnOnce(Ended) + Send + 'static,
) -> Option<CancellationToken> {
    let words = commands.first().map(Command::words)?;
    notices::action_begins();
    let (running, stop) = begin(repo.id(), words);
    let of_dialog = stop.clone();
    desk::spawn(async move {
        let mut how = Ended::Done;
        for command in commands {
            let goes = tags::goes_to(&repo, &command).await;
            let mut answer = repo.run(command.clone(), stop.clone()).await;
            how = how_it_ended(&command, &answer);
            let mut behind = None;
            if let Ok(Outcome::Done(done)) = &mut answer
                && let Some(push) = tags::after(&repo, &command, goes).await
            {
                behind = go_along(&repo, push, done, stop.clone()).await;
            }
            tell(&repo, &command, answer, stays);
            if let Some((push, answer)) = behind {
                tell(&repo, &push, answer, false);
            }
            if how != Ended::Done {
                break;
            }
        }
        ended(how);
        // A clone of the token is equal to none, so those that ended are known by being cancelled now.
        stop.cancel();
        STOPS.lock().unwrap_or_else(PoisonError::into_inner).retain(|(_, stop)| !stop.is_cancelled());
        // Not before all is told: the window would close over it.
        drop(running);
    });
    Some(of_dialog)
}

/// Sends the new tags behind a branch that has arrived. Then one sentence tells of both. The branch is there whatever becomes of them, so what did not go
/// well is given back, to be told for itself.
async fn go_along(repo: &Repo, push: Command, done: &mut Done, stop: CancellationToken) -> Option<(Command, Result<Outcome, Failure>)> {
    match repo.run(push.clone(), stop).await {
        Ok(Outcome::Done(tagged)) => {
            tags::after(repo, &push, None).await;
            let number = if let Command::PushTags { tags, .. } = &push { tags.len() } else { 0 };
            done.words = with_tags(&done.words, number);
            done.notes.extend(tagged.notes);
            None
        }
        other => Some((push, other)),
    }
}

/// "Published bow with 1 new tag."
fn with_tags(words: &str, number: usize) -> String {
    let words = words.strip_suffix('.').unwrap_or(words);
    format!("{} with {number} new {}.", if words.is_empty() { "Pushed" } else { words }, if number == 1 { "tag" } else { "tags" })
}

/// Something begins in this repository, and can be stopped by the toolbar and by whoever has the token.
fn begin(id: RepositoryId, words: String) -> (running::Running, CancellationToken) {
    let running = running::begin(words);
    let stop = running.stop();
    STOPS.lock().unwrap_or_else(PoisonError::into_inner).push((id, stop.clone()));
    (running, stop)
}

fn how_it_ended(command: &Command, answer: &Result<Outcome, Failure>) -> Ended {
    match answer {
        Ok(Outcome::Done(_)) => Ended::Done,
        Ok(Outcome::Ask(_)) => Ended::Asked,
        Err(failure) if even_unmerged(command, failure).is_some() => Ended::Asked,
        Err(_) => Ended::Failed,
    }
}

/// Asks what runs longest in this repository to stop, for the toolbar. It ends in its own orderly way.
pub(crate) fn stop(id: RepositoryId) {
    let stops = STOPS.lock().unwrap_or_else(PoisonError::into_inner);
    let first = stops.iter().find(|(of, stop)| *of == id && !stop.is_cancelled()).map(|(_, stop)| stop.clone());
    drop(stops);
    if let Some(stop) = first {
        stop.cancel();
    }
}

fn tell(repo: &Repo, command: &Command, answer: Result<Outcome, Failure>, stays: bool) {
    match answer {
        Ok(Outcome::Done(done)) => tell_done(repo, command, done),
        Ok(Outcome::Ask(ask)) => decide(repo, command, ask),
        Err(failure) => match even_unmerged(command, &failure) {
            Some(then) => questions::ask(unmerged(repo, then)),
            None if is_another_commit(command, &failure) => notices::trouble(not_done(command), committing::CHANGED),
            None => {
                let own = tags::way_out(repo, command, &failure.kind);
                notices::failed_with(not_done(command), &failure, &ways(repo, command, &failure, stays), own);
            }
        },
    }
}

fn tell_done(repo: &Repo, command: &Command, done: Done) {
    // What can be taken back is always told, or nobody would find the way.
    let is_discarded = matches!(command, Command::Discard(_) | Command::DiscardForGood(_) | Command::DiscardLines { .. });
    // Where the discarded work is has to be said, above all when no question said it before. Notes tell that less went than was asked for.
    let is_told = if is_discarded { done.notes.is_empty() } else { done.undo.is_some() || done.kept.is_some() };
    // Nothing on the screen shows that these are done.
    let is_told = is_told || done.notes.is_empty() && matches!(command, Command::UpdateSubmodules | Command::PullLargeFiles);
    // What the core says of it comes after that.
    let is_lfs = matches!(command, Command::TrackLargeFiles { .. });
    let own = if is_lfs || done.words.is_empty() && is_told { was_done(command) } else { String::new() };
    let said = [own.as_str(), done.words.as_str()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join(" ");
    let (words, warns) = sentences(&said, &done.notes);
    if !words.is_empty() {
        let mut banner = Banner::new(if warns { Kind::Warning } else { Kind::Done }, words);
        if let Some(number) = done.undo {
            // Of discarded files only the staged parts come back like this; the files themselves are in the trash.
            let words = if is_discarded { "Bring back what was staged" } else { way_back(command, number) };
            banner = banner.with_action(words, again(repo, Command::TakeBack(number)));
        } else if let Some(number) = done.kept {
            banner = banner.with_action("Look at what was kept", std::sync::Arc::new(there(repo, "bring-back", number.to_string())));
        }
        notices::show(banner);
    }
    // The text of Git or the service has its place in the dialog.
    for Note { text, failure } in &done.notes {
        if let Some(failure) = failure.as_ref().filter(|failure| !failure.details.is_empty()) {
            notices::failed(text, failure, &[]);
        }
    }
    if let Some(ask) = done.ask {
        decide(repo, &left_of(command), ask);
    }
}

/// What the button says that takes this number back. Of conflicts that were solved one after the other each goes back for itself, under one number.
fn way_back(command: &Command, number: u64) -> &'static str {
    if *command == Command::TakeBack(number) { "Take back the one before too" } else { "Undo" }
}

/// What is still to be done of a command that was done in part. A branch that was made is not made again, only gone to.
fn left_of(command: &Command) -> Command {
    match command {
        Command::CreateBranch { name, .. } => Command::Switch { to: Switch::Branch(name.clone()), carry: None },
        other => other.clone(),
    }
}

/// What can be taken back or is seen nowhere, and the core has no words for. A new commit stands under the box for the next one, with its own "Undo".
fn was_done(command: &Command) -> String {
    match command {
        Command::Commit(_, options) if options.amend.is_some() => "The last commit was changed.",
        Command::DiscardForGood(_) | Command::DiscardLines { for_good: true, .. } => "The changes were discarded for good.",
        Command::Discard(_) | Command::DiscardLines { .. } => {
            return format!("The changes were discarded. What was in the files is in the {TRASH}.");
        }
        Command::UpdateSubmodules => "The submodules are where they belong.",
        Command::PullLargeFiles => "The large files are here.",
        Command::TrackLargeFiles { what, .. } => {
            return format!("Git LFS keeps {} from now on. Commit .gitattributes too: it says so to everybody.", kept_in_lfs(what));
        }
        _ => "",
    }
    .to_owned()
}

/// "art/bow and all files with the ending .psd"
fn kept_in_lfs(what: &[Ignored]) -> String {
    let named = |what: &Ignored| match what {
        Ignored::File(path) => shown::line(&path.to_string()),
        Ignored::Folder(path) => format!("the files in {}", shown::line(&path.to_string())),
        Ignored::Ending(ending) => format!("all files with the ending .{}", shown::line(ending)),
    };
    match what {
        [one] => named(one),
        [first @ .., last] if what.len() <= 3 => format!("{} and {}", first.iter().map(named).collect::<Vec<_>>().join(", "), named(last)),
        _ => "the files you chose".to_owned(),
    }
}

/// What the banner says, and whether something in it has to be looked after.
fn sentences(words: &str, notes: &[Note]) -> (String, bool) {
    let mut all = Vec::new();
    if !words.is_empty() {
        all.push(words.to_owned());
    }
    for note in notes {
        all.push(note.text.clone());
        all.extend(note.failure.as_ref().map(ToString::to_string));
    }
    (all.join(" "), !notes.is_empty())
}

/// The command once more, or another one, in the same repository.
fn again(repo: &Repo, command: Command) -> Act {
    let repo = repo.clone();
    std::sync::Arc::new(move || run_in(repo.clone(), command.clone()))
}

/// What did not happen, and what became of the work. Every command has a sentence of its own: a new one does not compile without.
const fn not_done(command: &Command) -> &'static str {
    match command {
        Command::Commit(..) => committing::NOT_MADE,
        Command::UndoCommit(_) => "The commit was not undone.",
        Command::Discard(_) | Command::DiscardForGood(_) | Command::DiscardLines { .. } => "The changes were not discarded.",
        Command::Switch { .. } => "The branch was not switched.",
        Command::CreateBranch { .. } => "The branch was not created.",
        Command::RenameBranch { .. } => "The branch was not renamed.",
        Command::DeleteBranch(_) | Command::DeleteRemoteBranch(..) => "The branch was not deleted.",
        Command::CheckOutPullRequest(..) => "The pull request was not checked out.",
        Command::Stash { .. } => "The changes were not put aside.",
        Command::Unstash(_) => "The stashed changes were not brought back. They are still put aside.",
        Command::DropStash(_) => "The stashed changes were not discarded.",
        Command::Fetch(_) => "Nothing was fetched.",
        Command::Pull(_) | Command::PullInto(..) => "The branch was not pulled.",
        Command::BringContents(..) => "What is missing of the file was not fetched.",
        Command::Push { .. } | Command::ForcePush { .. } => "The branch was not pushed. Your commits are still here.",
        Command::Publish(..) => "The branch was not published. Your commits are still here.",
        Command::PushTags { .. } => "The tags were not pushed.",
        Command::Merge { .. } => "The branch was not merged.",
        Command::Rebase(_) => "The branch was not rebased.",
        Command::CherryPick(..) => "The commits were not cherry-picked.",
        Command::Revert(_) => "The commits were not reverted.",
        Command::Rewrite { .. } => "The commits were not changed.",
        Command::Reset { .. } => "The branch was not reset.",
        Command::GoOn { .. } | Command::Skip(_) => "It did not go on, and still waits.",
        Command::GiveUp(_) => "It was not given up, and still waits.",
        Command::Ignore(_) => "The files are not ignored.",
        Command::TakeBack(_) => "It was not taken back.",
        Command::AddWorktree(..) => "The worktree was not created.",
        Command::RemoveWorktree { .. } => "The worktree was not deleted.",
        Command::MoveWorktree { .. } => "The worktree was not moved.",
        Command::CreateTag { .. } => "The tag was not created.",
        Command::DeleteTag(..) => "The tag was not deleted.",
        Command::RemoveLock(_) => "The lock was not removed.",
        Command::Unstage(_) => "The files were not taken out of the index.",
        Command::LockWorktree(_, Some(_)) => "The worktree was not locked.",
        Command::LockWorktree(_, None) => "The worktree was not unlocked.",
        Command::PruneWorktrees => "The missing worktrees are still in the list.",
        Command::AddRemote(..) => "The remote was not added.",
        Command::ChangeRemote(..) => "The address of the remote was not changed.",
        Command::RemoveRemote(_) => "The remote was not removed.",
        Command::SolveWith(..) => "The file was not solved. It is as it was.",
        Command::MarkSolved { .. } => "The files were not marked as solved. They are as they were.",
        Command::Set(..) => "The setting was not saved.",
        Command::UpdateSubmodules => "The submodules were not updated.",
        Command::PullLargeFiles => "The large files were not fetched.",
        Command::TrackLargeFiles { .. } => "Git LFS does not keep the files.",
    }
}

/// The same without the hooks, for those that have a way to leave them out.
fn without_hooks(command: &Command) -> Option<Command> {
    match command {
        Command::Commit(text, options) => {
            Some(Command::Commit(text.clone(), asya_for_git_core::CommitOptions { without_hooks: true, ..options.clone() }))
        }
        Command::Push { branch, .. } => Some(Command::Push { branch: branch.clone(), without_hooks: true }),
        Command::PushTags { remote, tags, .. } => Some(Command::PushTags { remote: remote.clone(), tags: tags.clone(), hooks: false }),
        Command::GoOn { waiting, message, .. } => {
            Some(Command::GoOn { waiting: waiting.clone(), message: message.clone(), without_hooks: true })
        }
        _ => None,
    }
}

/// The ways out that can be gone from here. Whoever shows them takes those that the failure has.
fn ways(repo: &Repo, command: &Command, failure: &Failure, stays: bool) -> Vec<(WayOut, Act)> {
    let mut ways = vec![
        (WayOut::Pull, again(repo, Command::Pull(None))),
        (WayOut::Fetch, again(repo, Command::Fetch(None))),
        (WayOut::Stash, again(repo, Command::Stash { replace: false })),
    ];
    if can_retry(&failure.kind, stays) {
        ways.push((WayOut::Retry, again(repo, command.clone())));
    }
    if let Some(command) = without_hooks(command) {
        ways.push((WayOut::WithoutHooks, again(repo, command)));
    }
    let account = repo.account().map(|id| signing::account_key(&id));
    ways.push(match account {
        Some(key) => (WayOut::SignIn, std::sync::Arc::new(move || open::want("sign-in-again", key.clone()))),
        None => (WayOut::SignIn, std::sync::Arc::new(|| open::want("sign-in", ""))),
    });
    match &failure.kind {
        FailureKind::BranchElsewhere(folder) => {
            let (id, folder) = (repo.id(), folder.clone());
            ways.push((WayOut::OpenWorktree, std::sync::Arc::new(move || open::open_worktree(id, folder.clone()))));
        }
        FailureKind::RepositoryGone(_) => {
            let id = repo.id();
            ways.push((WayOut::Locate, std::sync::Arc::new(move || open::want("locate-repository", id.0.to_string()))));
        }
        FailureKind::Locked(path) => {
            let (repo, path) = (repo.clone(), path.clone());
            ways.push((WayOut::RemoveLock, std::sync::Arc::new(move || look_at_lock(&repo, path.clone()))));
        }
        FailureKind::FolderNotChosen(_) => {
            let (on, repo) = (again(repo, command.clone()), repo.clone());
            ways.push((
                WayOut::UseFolder,
                std::sync::Arc::new(move || {
                    repo.use_folder();
                    on();
                }),
            ));
        }
        FailureKind::Conflicts(_) => ways.push((WayOut::SolveConflicts, std::sync::Arc::new(there(repo, "solve-conflicts", "")))),
        FailureKind::NoPermission => ways.push((WayOut::Fork, std::sync::Arc::new(there(repo, "fork-repository", "")))),
        // Opening it again asks for it.
        FailureKind::NotTrusted => {
            let id = repo.id();
            ways.push((WayOut::Trust, std::sync::Arc::new(move || open::open(id))));
        }
        FailureKind::GitMissing | FailureKind::GitTooOld(_) => {
            ways.push((WayOut::GetGit, std::sync::Arc::new(|| open::want("settings", "git"))));
        }
        FailureKind::NoIdentity => ways.push((WayOut::SetIdentity, std::sync::Arc::new(|| open::want("set-identity", "")))),
        _ => {}
    }
    ways
}

/// What the user saw at the press is not what there is now, so the commit would be another one.
fn is_another_commit(command: &Command, failure: &Failure) -> bool {
    matches!(command, Command::Commit(..)) && failure.kind == FailureKind::ChangedMeanwhile
}

/// Whether the error itself offers to try again. What the user saw may be over: then the same would only fail again. And a dialog that stays has its button.
fn can_retry(kind: &FailureKind, stays: bool) -> bool {
    !stays && *kind != FailureKind::ChangedMeanwhile
}

/// Opens a dialog that is about what is open. If that is another repository or worktree by then, it only goes back to this one.
fn there(repo: &Repo, dialog: &'static str, text: impl Into<String>) -> impl Fn() + Send + Sync + 'static {
    let (repo, text) = (repo.clone(), text.into());
    move || {
        if open::is_here(&repo) {
            open::want(dialog, text.clone());
        } else {
            open::open_worktree(repo.id(), repo.folder());
        }
    }
}

/// Asks before a lock is removed: it may belong to a program that is still at work.
fn look_at_lock(repo: &Repo, path: PathBuf) {
    let repo = repo.clone();
    desk::spawn(async move {
        match repo.lock(path).await {
            Ok(Some(lock)) => questions::ask(lock_question(&repo, lock)),
            Ok(None) => notices::show(Banner::new(Kind::Done, "The lock is gone already. Try it again.")),
            Err(failure) => notices::failed("The lock could not be looked at.", &failure, &[]),
        }
    });
}

fn lock_question(repo: &Repo, lock: LockFile) -> Question {
    let age = SystemTime::now().duration_since(lock.written).unwrap_or_default();
    let text = format!(
        "{} is from {}. Another program may still be working in this repository. Remove the lock only if none is.",
        lock.path.display(),
        ago(age)
    );
    let act = again(repo, Command::RemoveLock(lock));
    Question::new("Remove the lock?", text).deleting("Remove the lock", move || act()).of(Spot::of(repo))
}

/// How long something is ago: "4 minutes ago".
pub(crate) fn ago(age: Duration) -> String {
    const MINUTE: u64 = 60;
    const HOUR: u64 = 60 * MINUTE;
    const DAY: u64 = 24 * HOUR;
    let of = |number: u64, one: &str| format!("{number} {one}{} ago", if number == 1 { "" } else { "s" });
    match age.as_secs() {
        0..MINUTE => "just now".to_owned(),
        seconds @ MINUTE..HOUR => of(seconds / MINUTE, "minute"),
        seconds @ HOUR..DAY => of(seconds / HOUR, "hour"),
        seconds => of(seconds / DAY, "day"),
    }
}

/// "1 file", "3 files".
pub(crate) fn files(number: usize) -> String {
    format!("{number} {}", if number == 1 { "file" } else { "files" })
}

/// "1 commit that is", "3 commits that are".
fn those(number: usize) -> String {
    format!("{} that {}", commits(number), if number == 1 { "is" } else { "are" })
}

/// "1 commit", "3 commits".
pub(crate) fn commits(number: usize) -> String {
    format!("{number} {}", if number == 1 { "commit" } else { "commits" })
}

fn names(paths: &[RepoPath]) -> Vec<String> {
    paths.iter().map(ToString::to_string).collect()
}

/// Asks what the core wants to know. Every answer runs in the repository that was asked about.
fn decide(repo: &Repo, command: &Command, ask: Ask) {
    if let Ask::Solve { why, .. } = &ask
        && open::is_here(repo)
    {
        open::want("solve-conflicts", why.as_ref().map(ToString::to_string).unwrap_or_default());
        return;
    }
    questions::ask(question(repo, command, ask).of(Spot::of(repo)));
}

/// What deletes the branch all the same, if this failed for commits that are nowhere else. None if nobody has to be asked that.
fn even_unmerged(command: &Command, failure: &Failure) -> Option<Command> {
    match (command, &failure.kind) {
        (Command::DeleteBranch(delete), FailureKind::NotMerged(_)) if !delete.not_merged => {
            Some(Command::DeleteBranch(asya_for_git_core::Delete { not_merged: true, ..delete.clone() }))
        }
        _ => None,
    }
}

/// Commits that are nowhere else go with the branch only after a word of its own.
fn unmerged(repo: &Repo, then: Command) -> Question {
    let text = "It has commits that are in no other branch and at no remote. Right afterwards that can be taken back, later it can't.";
    Question::new("Delete the branch with its commits?", text).deleting("Delete", runs(repo, vec![then])).of(Spot::of(repo))
}

/// What one answer runs.
fn runs(repo: &Repo, commands: Vec<Command>) -> impl Fn() + Send + Sync + 'static {
    let repo = repo.clone();
    move || run_all(repo.clone(), commands.clone(), |_| {})
}

fn with_carry(command: &Command, carry: Carry) -> Command {
    match command.clone() {
        Command::Switch { to, .. } => Command::Switch { to, carry: Some(carry) },
        other => other,
    }
}

fn question(repo: &Repo, command: &Command, ask: Ask) -> Question {
    match ask {
        Ask::Changes => Question::new("Take your changes with you?", "You have changes that are not committed. They can come along, or be put aside on this branch until you are back.")
            .way("Put them aside", runs(repo, vec![with_carry(command, Carry::Stash { replace: false })]))
            .way("Bring them along", runs(repo, vec![with_carry(command, Carry::Bring)])),
        Ask::ReplaceStash(then) => Question::new(
            "Replace the stashed changes?",
            "This branch has changes put aside already, and keeps one set of them. The older ones go; right afterwards that can be taken back.",
        )
        .deleting("Replace", runs(repo, vec![*then])),
        Ask::NoTrash { files: left, then } => Question::new(
            format!("Discard {} for good?", files(left.len())),
            format!("There is no {TRASH} for them here, so nobody can bring them back."),
        )
        .about(names(&left))
        .deleting("Discard for good", runs(repo, vec![*then])),
        Ask::NoTrashForWorktree => {
            let then = match command.clone() {
                Command::RemoveWorktree { folder, told, .. } => Command::RemoveWorktree { folder, told, for_good: true },
                other => other,
            };
            Question::new("Delete the worktree for good?", format!("There is no {TRASH} for its folder, so nobody can bring it back."))
                .deleting("Delete for good", runs(repo, vec![then]))
        }
        Ask::WorktreeLocked(reason) => {
            let why = reason.filter(|reason| !reason.trim().is_empty()).map(|reason| format!(" The reason: {}", shown::line(&reason))).unwrap_or_default();
            let question = Question::new("Unlock the worktree?", format!("Somebody locked it so that it stays.{why}"));
            match command {
                Command::RemoveWorktree { folder, .. } | Command::MoveWorktree { from: folder, .. } => {
                    question.way("Unlock and go on", runs(repo, vec![Command::LockWorktree(folder.clone(), None), command.clone()]))
                }
                _ => question.leaving("Close"),
            }
        }
        Ask::Diverged { branch, ahead, behind } => Question::new(
            "Merge or rebase?",
            format!(
                "You have {} not at the remote, and it has {} not here. A merge joins both with one more commit; a rebase makes yours again after the others.",
                those(ahead as usize),
                those(behind as usize)
            ),
        )
        .way("Merge", runs(repo, vec![Command::PullInto(branch.clone(), Pull::Merge)]))
        .way("Rebase", runs(repo, vec![Command::PullInto(branch, Pull::Rebase)])),
        Ask::Solve { conflicts, why } => solve(repo, &conflicts, why.as_ref()),
        Ask::Marks(left) => Question::new(
            format!("Take {} with marks of a conflict?", files(left.len())),
            "They still have lines like <<<<<<< in them. Taken as they are, these lines go into the commit.",
        )
        .about(names(&left))
        .deleting("Take them anyway", runs(repo, vec![Command::MarkSolved { files: left, anyway: true }]))
        .leaving("Look again"),
        Ask::ChooseSide(left) => {
            let all = |side: Side| left.iter().map(|path| Command::SolveWith(path.clone(), side)).collect::<Vec<_>>();
            Question::new("Which side?", "Their contents can't be read from this disk, so one side has to be taken.")
                .about(names(&left))
                .way("That of this branch", runs(repo, all(Side::Ours)))
                .way("That of the other one", runs(repo, all(Side::Theirs)))
        }
    }
}

fn solve(repo: &Repo, conflicts: &[RepoPath], why: Option<&Failure>) -> Question {
    let (title, text) = if conflicts.is_empty() {
        let why = why.map(ToString::to_string).unwrap_or_default();
        ("It waits for you".to_owned(), format!("{why} Nothing is lost: it goes on from here, or can be given up."))
    } else {
        let what =
            if conflicts.len() == 1 { "1 file has a conflict".to_owned() } else { format!("{} have conflicts", files(conflicts.len())) };
        (what, "Both sides changed the same lines. They are marked in the list of changes; until they are solved it waits.".to_owned())
    };
    let question = Question::new(title, text).about(names(conflicts)).leaving("Solve it");
    match repo.waiting() {
        Some(waiting) => question.deleting("Give it up", runs(repo, vec![Command::GiveUp(waiting)])),
        None => question,
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_core::CommitOptions;
    use asya_for_git_model::{BranchName, CommitText, RemoteName, TagName};

    use super::*;

    fn note(text: &str, failure: Option<Failure>) -> Note {
        Note { text: text.into(), failure }
    }

    #[test]
    fn notes_always_stand_in_the_banner() {
        assert_eq!(sentences("", &[]), (String::new(), false));
        assert_eq!(sentences("Pushed to origin.", &[]), ("Pushed to origin.".into(), false));
        let left = [note("A file stayed.", None), note("The tag was not pushed.", Some(Failure::new(FailureKind::Cancelled)))];
        let (words, warns) = sentences("", &left);
        assert!(warns && words.starts_with("A file stayed. The tag was not pushed. "), "{words}");
    }

    #[test]
    fn where_discarded_work_is_is_always_said() {
        assert!(was_done(&Command::Discard(Vec::new())).contains(&format!("in the {TRASH}")));
        assert_eq!(was_done(&Command::Fetch(None)), "");
    }

    #[test]
    fn what_is_seen_nowhere_is_said() {
        let (psd, bow) = (Ignored::Ending("psd".into()), Ignored::File(RepoPath::new("art/bow.psd").unwrap()));
        let art = Ignored::Folder(RepoPath::new("art").unwrap());
        let keep = Command::TrackLargeFiles { what: vec![psd.clone()], files: Vec::new() };
        assert!(was_done(&keep).starts_with("Git LFS keeps all files with the ending .psd from now on. Commit .gitattributes"));
        assert_eq!(kept_in_lfs(std::slice::from_ref(&bow)), "art/bow.psd");
        assert_eq!(kept_in_lfs(&[bow, art.clone(), psd]), "art/bow.psd, the files in art and all files with the ending .psd");
        assert_eq!(kept_in_lfs(&std::array::from_fn::<_, 4, _>(|_| art.clone())), "the files you chose");
        assert!(!was_done(&Command::PullLargeFiles).is_empty() && !was_done(&Command::UpdateSubmodules).is_empty());
    }

    #[test]
    fn a_missing_git_lfs_is_said_plainly() {
        let missing = Failure::new(FailureKind::LfsMissing);
        for command in [Command::PullLargeFiles, Command::TrackLargeFiles { what: Vec::new(), files: Vec::new() }] {
            assert!(!not_done(&command).is_empty());
        }
        assert!(missing.to_string().contains("Git LFS") && missing.to_string().contains("not installed"), "{missing}");
    }

    #[test]
    fn a_lock_that_stays_is_not_one_that_was_not_made() {
        let lock = |reason: Option<&str>| not_done(&Command::LockWorktree("/boats/bow".into(), reason.map(str::to_owned)));
        assert_eq!([lock(Some("")), lock(None)], ["The worktree was not locked.", "The worktree was not unlocked."]);
    }

    #[test]
    fn hooks_are_left_out_only_where_that_is_possible() {
        let commit = Command::Commit(CommitText::default(), CommitOptions { sign_off: true, ..CommitOptions::default() });
        let Some(Command::Commit(_, options)) = without_hooks(&commit) else { panic!("a commit has hooks") };
        assert!(options.without_hooks && options.sign_off, "what else was chosen stays");
        let push = Command::Push { branch: BranchName::new("main").unwrap(), without_hooks: false };
        assert!(matches!(without_hooks(&push), Some(Command::Push { without_hooks: true, .. })));
        let tags = |hooks| Command::PushTags { remote: RemoteName::origin(), tags: vec![TagName::new("v1").unwrap()], hooks };
        assert_eq!(without_hooks(&tags(true)), Some(tags(false)));
        assert_eq!(without_hooks(&Command::Fetch(None)), None);
    }

    #[test]
    fn one_sentence_tells_of_the_branch_and_its_tags() {
        assert_eq!(with_tags("Published bow.", 1), "Published bow with 1 new tag.");
        assert_eq!(with_tags("Pushed to origin.", 2), "Pushed to origin with 2 new tags.");
        assert_eq!(with_tags("", 1), "Pushed with 1 new tag.");
    }

    #[test]
    fn a_dialog_learns_whether_it_is_over() {
        let fetch = Command::Fetch(None);
        let ended = |answer| how_it_ended(&fetch, &answer);
        assert_eq!(ended(Ok(Outcome::Done(Done::default()))), Ended::Done);
        assert_eq!(ended(Ok(Outcome::Ask(Ask::Changes))), Ended::Asked);
        assert_eq!(ended(Err(Failure::new(FailureKind::Offline))), Ended::Failed);
    }

    #[test]
    fn a_dialog_stops_only_what_it_began() {
        // No other test has this repository.
        let id = RepositoryId(9_301);
        let (_pushing, push) = begin(id, "Pushing bow".into());
        let (_adding, add) = begin(id, "Creating a worktree".into());
        add.cancel();
        assert!(add.is_cancelled() && !push.is_cancelled());
        stop(id);
        assert!(push.is_cancelled(), "the toolbar stops the one that still runs");
    }

    #[test]
    fn a_commit_of_what_nobody_saw_says_what_to_look_at() {
        let commit = Command::Commit(CommitText::default(), CommitOptions::default());
        assert!(is_another_commit(&commit, &Failure::new(FailureKind::ChangedMeanwhile)));
        assert!(!is_another_commit(&commit, &Failure::new(FailureKind::Offline)));
        assert!(!is_another_commit(&Command::Stash { replace: false }, &Failure::new(FailureKind::ChangedMeanwhile)));
    }

    #[test]
    fn the_next_conflict_that_goes_back_is_named_as_such() {
        assert_eq!(way_back(&Command::TakeBack(7), 7), "Take back the one before too");
        assert_eq!(way_back(&Command::TakeBack(7), 8), "Undo", "it can be done again");
        assert_eq!(way_back(&Command::Fetch(None), 7), "Undo");
    }

    #[test]
    fn a_dialog_that_stays_tries_again_itself() {
        assert!(can_retry(&FailureKind::Offline, false) && !can_retry(&FailureKind::Offline, true));
        assert!(!can_retry(&FailureKind::ChangedMeanwhile, false));
    }

    #[test]
    fn unmerged_commits_are_asked_about_once() {
        let name = BranchName::new("bow").unwrap();
        let delete = |not_merged| Command::DeleteBranch(asya_for_git_core::Delete { name: name.clone(), not_merged, at_remote: None });
        let failure = Failure::new(FailureKind::NotMerged(name.clone()));
        assert_eq!(even_unmerged(&delete(false), &failure), Some(delete(true)));
        assert_eq!(even_unmerged(&delete(true), &failure), None, "it was asked already");
        assert_eq!(even_unmerged(&delete(false), &Failure::new(FailureKind::ChangedMeanwhile)), None);
    }

    #[test]
    fn a_branch_that_was_made_is_only_gone_to() {
        let name = BranchName::new("longer-bow").unwrap();
        let create = Command::CreateBranch { name: name.clone(), from: None, follow: false, switch: None };
        assert_eq!(left_of(&create), Command::Switch { to: Switch::Branch(name), carry: None });
    }

    #[test]
    fn the_answer_about_open_changes_goes_into_the_switch() {
        let to = Switch::Branch(BranchName::new("longer-bow").unwrap());
        let switch = Command::Switch { to: to.clone(), carry: None };
        assert_eq!(with_carry(&switch, Carry::Bring), Command::Switch { to, carry: Some(Carry::Bring) });
    }

    #[test]
    fn time_is_told_in_words() {
        let ago = |seconds| ago(Duration::from_secs(seconds));
        assert_eq!(
            [ago(59), ago(60), ago(240), ago(7200), ago(86_400)],
            ["just now", "1 minute ago", "4 minutes ago", "2 hours ago", "1 day ago"]
        );
    }
}
