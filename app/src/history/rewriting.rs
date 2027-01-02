//! Changing commits that are made already: another order, several as one, another message, or the branch at an older one. The core does it
//! ([`Command::Rewrite`], [`Command::Reset`]); here is what it is asked for, and what the user is asked before.

use std::{
    collections::BTreeSet,
    sync::{
        Mutex, PoisonError,
        atomic::{AtomicBool, Ordering},
    },
};

use asya_for_git_core::{Action, Carry, Command, CommitRow, ConfigKey, History, HistoryOf, LastCommit, Pushed, Repo, ResetKind, Step};
use asya_for_git_model::{
    BranchName, Commit, CommitText, Failure, FailureKind, ObjectId, Person, RepoPath, Revision, Status, TagName, Tracking,
};

use tokio_util::sync::CancellationToken;

use crate::{
    committing, desk,
    doing::{self, Ended},
    notices, open,
    questions::{self, Question},
    shown, tags,
};

/// So many commits are looked through at once.
const PIECE: usize = 500;

/// What becomes of the chosen commits. The numbers are places in the history, the newest commit is 0.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Change {
    /// They go over the one at this place.
    Before(usize),
    /// They become one with it.
    Onto(usize),
    /// The one that is chosen gets another message.
    Reword,
}

/// How many commits are made again, from the newest on.
fn depth(places: &BTreeSet<usize>, change: Change) -> usize {
    let chosen = places.last().map_or(0, |last| last + 1);
    match change {
        Change::Before(gap) => chosen.max(gap),
        Change::Onto(target) => chosen.max(target + 1),
        Change::Reword => chosen,
    }
}

/// The new order, the newest first. What becomes one is in one group, the oldest first.
fn arranged(places: &BTreeSet<usize>, change: Change) -> Vec<Vec<usize>> {
    let depth = depth(places, change);
    let stays = |place: &usize| !places.contains(place);
    match change {
        Change::Before(gap) => {
            let above = (0..gap).filter(stays);
            above.chain(places.iter().copied()).chain((gap..depth).filter(stays)).map(|place| vec![place]).collect()
        }
        Change::Onto(target) => {
            let group = |place: usize| {
                if place != target {
                    return vec![place];
                }
                let mut all = places.clone();
                all.insert(target);
                all.into_iter().rev().collect()
            };
            (0..depth).filter(|place| *place == target || stays(place)).map(group).collect()
        }
        Change::Reword => (0..depth).map(|place| vec![place]).collect(),
    }
}

/// The same for Git, the oldest first.
fn steps(ids: &[ObjectId], places: &BTreeSet<usize>, change: Change) -> Vec<Step> {
    let step = |number: usize, place: usize| {
        let id = ids[place].clone();
        match change {
            Change::Reword if places.contains(&place) => Step::Reword(id),
            _ if number > 0 => Step::Squash(id),
            _ => Step::Pick(id),
        }
    };
    let groups = arranged(places, change).into_iter().rev();
    groups.flat_map(|group| group.into_iter().enumerate().map(|(number, place)| step(number, place)).collect::<Vec<_>>()).collect()
}

/// A message that is still to be written, for the dialog.
#[derive(Clone)]
pub(crate) struct Wording {
    pub(crate) title: String,
    pub(crate) button: &'static str,
    pub(crate) text: CommitText,
    /// It is said that these are at the remote already.
    pub(crate) is_pushed: bool,
    work: Work,
}

/// What is run.
#[derive(Clone)]
struct Work {
    repo: Repo,
    base: Option<ObjectId>,
    seen: ObjectId,
    steps: Vec<Step>,
    /// Where the commits are afterwards, and how many there are then.
    follow: Follow,
}

/// The commits have other ids afterwards, so the list finds the chosen ones by their places.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Follow {
    /// The newest one before.
    seen: ObjectId,
    /// The newest one afterwards. Not known while it runs.
    newest: Option<ObjectId>,
    count: usize,
    rows: Vec<usize>,
}

/// Whether a history is the one that is waited for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fit {
    Yes,
    /// It is from before, or from the middle.
    NotYet,
    /// Something else was done since: the places say nothing in it.
    Over,
}

static WORDING: Mutex<Option<Wording>> = Mutex::new(None);
static FOLLOW: Mutex<Option<Follow>> = Mutex::new(None);
/// Commits are being made again. The places in the list are those of before, so no other move begins meanwhile.
static IS_RUNNING: AtomicBool = AtomicBool::new(false);

/// The one rewrite that there can be at a time. It is over when this is dropped.
struct Turn;

impl Turn {
    fn take() -> Option<Self> {
        (!IS_RUNNING.swap(true, Ordering::AcqRel)).then_some(Self)
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        IS_RUNNING.store(false, Ordering::Release);
    }
}

/// The message that the dialog is for.
pub(crate) fn wording() -> Option<Wording> {
    WORDING.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

fn follow(next: Option<Follow>) {
    *FOLLOW.lock().unwrap_or_else(PoisonError::into_inner) = next;
}

/// Which rows are to be chosen now that the history of what is checked out is this one. Only once, and not by a history from before the commits were made
/// again. A list that is searched has to ask as well, although it has other rows: or a later history would be taken for this one.
pub(crate) fn followed(now: &History) -> Option<Vec<usize>> {
    let mut follow = FOLLOW.lock().unwrap_or_else(PoisonError::into_inner);
    taken(&mut follow, now.count(), now.id(0))
}

fn taken(follow: &mut Option<Follow>, count: usize, newest: Option<&ObjectId>) -> Option<Vec<usize>> {
    let fit = follow.as_ref()?.fits(count, newest);
    follow.take_if(|_| fit != Fit::NotYet).filter(|_| fit == Fit::Yes).map(|follow| follow.rows)
}

/// It was done, and this is the newest commit now.
fn settle(newest: Option<ObjectId>) {
    let mut follow = FOLLOW.lock().unwrap_or_else(PoisonError::into_inner);
    match newest {
        Some(newest) => {
            if let Some(follow) = &mut *follow {
                follow.newest = Some(newest);
            }
        }
        None => *follow = None,
    }
}

/// The list is about something else now.
pub(crate) fn forget() {
    follow(None);
}

impl Follow {
    fn fits(&self, count: usize, newest: Option<&ObjectId>) -> Fit {
        match (&self.newest, newest) {
            (_, Some(newest)) if *newest == self.seen => Fit::NotYet,
            (Some(own), Some(newest)) => {
                if own == newest {
                    Fit::Yes
                } else {
                    Fit::Over
                }
            }
            // Nothing else commits while it runs, so the number tells the end from the middle.
            (None, Some(_)) if count == self.count => Fit::Yes,
            _ => Fit::NotYet,
        }
    }
}

impl Work {
    /// What it gives stops it.
    fn run(self, message: Option<CommitText>, turn: Option<Turn>, ended: impl FnOnce(Ended) + Send + 'static) -> Option<CancellationToken> {
        follow(Some(self.follow));
        // The dialog for the message stays if it fails.
        let asks_in_dialog = message.is_some();
        let command = Command::Rewrite { base: self.base, seen: self.seen, steps: self.steps, message };
        let repo = self.repo.clone();
        doing::run_each(self.repo, vec![command], asks_in_dialog, move |how| {
            // The core looked at the repository again before it said that it was done.
            settle(if how == Ended::Done { repo.status().and_then(|status| status.head.commit().cloned()) } else { None });
            drop(turn);
            ended(how);
        })
    }
}

impl Wording {
    /// Makes the commits again with this message. `ended` is called on a thread of Tokio's: until it was done, the message is only in the dialog.
    /// What it gives stops it.
    pub(crate) fn finish(self, summary: &str, description: &str, ended: impl FnOnce(Ended) + Send + 'static) -> Option<CancellationToken> {
        let text = CommitText { summary: summary.trim().to_owned(), description: description.to_owned(), ..self.text };
        self.work.run(Some(text), Turn::take(), ended)
    }
}

/// Changes the commits at these places. What others have already is asked about, and a new message is asked for. While that is done for others, nothing
/// happens: the places may be wrong.
pub(crate) fn begin(repo: Repo, history: History, places: BTreeSet<usize>, change: Change) {
    let depth = depth(&places, change);
    let ids: Vec<_> = (0..depth).filter_map(|place| history.id(place).cloned()).collect();
    let order = arranged(&places, change);
    let is_same = change != Change::Reword && order.iter().flatten().copied().eq(0..depth) && order.len() == depth;
    let (Some(seen), false) = (ids.first().cloned().filter(|_| ids.len() == depth && !places.is_empty()), is_same) else { return };
    let Some(turn) = Turn::take() else { return };
    let base = history.id(depth).cloned();
    if base.is_none() && history.is_cut_off() {
        notices::trouble("The commits were not changed.", "They are older than what is listed here.");
        return;
    }
    let rows = order.iter().enumerate().filter(|(_, group)| match change {
        Change::Onto(target) => group.contains(&target),
        _ => group.iter().any(|place| places.contains(place)),
    });
    let rows = rows.map(|(row, _)| row).collect();
    let follow = Follow { seen: seen.clone(), newest: None, count: history.count() - (depth - order.len()), rows };
    let work = Work { repo, base, seen, steps: steps(&ids, &places, change), follow };
    desk::spawn(async move {
        if let Err(failure) = ask(work, &history, &places, change, depth, turn).await {
            notices::failed("The commits were not changed.", &failure, &[]);
        }
    });
}

/// Whether a rebase stops because of this change: Git knows the file, and it is no work within a submodule.
fn is_in_the_way(change: &asya_for_git_model::Change) -> bool {
    change.tracking == Tracking::Tracked && (change.submodule.is_none() || change.staged)
}

/// Git's own words for yes.
fn is_yes(value: &str) -> bool {
    ["true", "yes", "on", "1", ""].iter().any(|yes| value.trim().eq_ignore_ascii_case(yes))
}

/// Why these commits can't be made again, if one of them is a merge.
fn words_of_merge(commits: &[CommitRow]) -> Option<String> {
    let merge = &commits.iter().find(|row| row.commit.is_merge())?.commit;
    let (id, summary) = (merge.id.short(), shown::line(&merge.summary));
    Some(format!("{id} \u{201c}{summary}\u{201d} is a merge, and a merge can't be made again. Choose commits that came after it."))
}

/// Fails if changes in files keep commits from being made again. It is told before anybody writes a message for them.
async fn clean_enough(repo: &Repo) -> Result<(), Failure> {
    let changed =
        |status: &Status| status.changes.iter().filter(|change| is_in_the_way(change)).map(|change| change.path.clone()).collect();
    let files: Vec<RepoPath> = repo.status().map(|status| changed(&status)).unwrap_or_default();
    if files.is_empty() {
        return Ok(());
    }
    let puts_aside = match ConfigKey::new("rebase.autoStash") {
        Ok(key) => repo.setting(&key).await?.is_some_and(|setting| is_yes(&setting.value)),
        Err(_) => false,
    };
    if puts_aside { Ok(()) } else { Err(Failure::new(FailureKind::WouldOverwrite(files))) }
}

/// Whether the remote may have a commit. Without a remote no commit is marked as not pushed, and none of them is at one.
pub(crate) fn is_pushed(row: &CommitRow, has_remote: bool) -> bool {
    has_remote && !row.is_not_pushed
}

async fn ask(work: Work, history: &History, places: &BTreeSet<usize>, change: Change, depth: usize, turn: Turn) -> Result<(), Failure> {
    let rows = work.repo.commits(history, 0, depth).await?;
    let Some(oldest) = rows.last().filter(|_| rows.len() == depth) else { return Err(Failure::new(FailureKind::ChangedMeanwhile)) };
    if let Some(text) = words_of_merge(&rows) {
        notices::trouble("The commits were not changed.", &text);
        return Ok(());
    }
    clean_enough(&work.repo).await?;
    // Whoever has a commit has all before it: if the oldest one is only here, all of them are.
    let is_pushed = is_pushed(oldest, !work.repo.remotes().is_empty());
    let (title, button, named) = match change {
        Change::Before(_) => {
            if is_pushed {
                questions::ask(question_of_pushed(work));
            } else {
                notices::action_begins();
                work.run(None, Some(turn), |_| {});
            }
            return Ok(());
        }
        Change::Reword => ("Change the message".to_owned(), "Change it", places.iter().copied().collect::<Vec<_>>()),
        Change::Onto(target) => {
            let mut all = places.clone();
            all.insert(target);
            (
                format!("Squash {}", doing::commits(all.len())),
                "Squash",
                std::iter::once(target).chain(all.into_iter().rev().filter(|place| *place != target)).collect(),
            )
        }
    };
    let commits: Vec<_> = named.into_iter().filter_map(|place| rows.get(place)).map(|row| row.commit.clone()).collect();
    let wording = Wording { title, button, text: joined(&commits), is_pushed, work };
    *WORDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(wording);
    open::want("commit-message", "");
    Ok(())
}

fn question_of_pushed(work: Work) -> Question {
    let spot = open::Spot::of(&work.repo);
    let text = "They are at the remote already. They are made again with other ids, so the next push has to replace those there, and whoever works on them has to fetch anew.";
    Question::new("Change commits that others may have?", text)
        .way("Change them", move || {
            // The toolbar stops it.
            work.clone().run(None, Turn::take(), |_| {});
        })
        .of(spot)
}

/// The message of commits that become one: that of the first, and under it those of the others. Everybody who wrote one of them stays named.
fn joined(commits: &[Commit]) -> CommitText {
    let Some((first, others)) = commits.split_first() else { return CommitText::default() };
    let whole = |commit: &Commit| {
        [commit.summary.trim(), commit.body.trim()].into_iter().filter(|part| !part.is_empty()).collect::<Vec<_>>().join("\n\n")
    };
    let parts = std::iter::once(first.body.trim().to_owned()).chain(others.iter().map(whole)).filter(|part| !part.is_empty());
    let mut co_authors: Vec<Person> = Vec::new();
    for person in commits.iter().flat_map(|commit| std::iter::once(&commit.author.person).chain(&commit.co_authors)) {
        let is_known = person.email == first.author.person.email || co_authors.iter().any(|known| known.email == person.email);
        if !is_known {
            co_authors.push(person.clone());
        }
    }
    CommitText { summary: first.summary.clone(), description: parts.collect::<Vec<_>>().join("\n\n"), co_authors }
}

/// Moves the branch to an older commit, after the question what becomes of the changes since. What is there already is read first.
pub(crate) fn reset(repo: Repo, to: ObjectId, seen: ObjectId) {
    if let Some(why) = repo.possible().why_not(Action::ResetToCommit) {
        notices::trouble("The branch was not reset.", &format!("{why}."));
        return;
    }
    desk::spawn(async move {
        match leaving(&repo, &to).await {
            Ok((count, is_pushed)) => questions::ask(question_of_reset(repo, to, seen, count, is_pushed)),
            Err(failure) => notices::failed("The branch was not reset.", &failure, &[]),
        }
    });
}

/// How many commits leave the branch, and whether one of them may be at the remote.
async fn leaving(repo: &Repo, to: &ObjectId) -> Result<(usize, bool), Failure> {
    let after = Revision::Range(Box::new(to.clone().into()), Box::new(Revision::Head));
    let history = repo.history(&HistoryOf::Of(after)).await?;
    let count = history.count();
    if repo.remotes().is_empty() {
        return Ok((count, false));
    }
    // From the oldest on: those were pushed first.
    let mut end = count;
    while end > 0 {
        let from = end.saturating_sub(PIECE);
        if repo.commits(&history, from, end - from).await?.iter().any(|row| is_pushed(row, true)) {
            return Ok((count, true));
        }
        end = from;
    }
    Ok((count, false))
}

#[allow(clippy::needless_pass_by_value, reason = "what a menu hands over ends here")]
fn question_of_reset(repo: Repo, to: ObjectId, seen: ObjectId, count: usize, is_pushed: bool) -> Question {
    let spot = open::Spot::of(&repo);
    let branch = repo.branch().map_or_else(|| "what is checked out".to_owned(), |name| name.to_string());
    let title = format!("Reset {branch} to {}?", to.short());
    let run = |kind| {
        let (repo, to, seen) = (repo.clone(), to.clone(), seen.clone());
        move || doing::run_in(repo.clone(), Command::Reset { to: to.clone(), seen: seen.clone(), kind })
    };
    Question::new(title, words_of_reset(count, is_pushed))
        .way("Keep the changes", run(ResetKind::Mixed))
        .deleting("Discard the changes", run(ResetKind::Hard))
        .of(spot)
}

fn words_of_reset(count: usize, is_pushed: bool) -> String {
    let (commits, leave, they) =
        if count == 1 { ("The commit".to_owned(), "leaves", "it") } else { (format!("The {}", doing::commits(count)), "leave", "they") };
    let mut text = format!(
        "{commits} after it {leave} the branch. What {they} changed can stay in your files as changes, or go too: then your files are as that commit has them, and changes that are not committed go as well. Right afterwards all of it can be taken back with \u{201c}Undo\u{201d}."
    );
    if is_pushed {
        text.push_str(" Others may have these commits, as they are at the remote already: the next push has to replace those there, and whoever works on them has to fetch anew.");
    }
    text
}

/// Copies commits, the oldest first, to another branch, which is checked out for it.
#[allow(clippy::needless_pass_by_value, reason = "what a menu hands over ends here")]
pub(crate) fn cherry_pick_to(repo: Repo, commits: Vec<ObjectId>, branch: BranchName) {
    let has_changes = repo.status().is_some_and(|status| !status.is_clean());
    let run = |carry| {
        let (repo, command) = (repo.clone(), Command::CherryPick(commits.clone(), Some((branch.clone(), carry))));
        move || doing::run_in(repo.clone(), command.clone())
    };
    if !has_changes {
        run(Carry::Bring)();
        return;
    }
    let text = format!(
        "The commits go to {branch}, which is checked out for it, and you have changes that are not committed. They can be put aside on this branch until you are back, or come along."
    );
    questions::ask(
        Question::new("Take your changes with you?", text)
            .way("Put them aside", run(Carry::Stash { replace: false }))
            .way("Bring them along", run(Carry::Bring))
            .of(open::Spot::of(&repo)),
    );
}

/// Undoes this commit if it is still the newest and nobody else has it, after the question of the box for the next commit.
pub(crate) fn undo(repo: Repo, commit: ObjectId) {
    const TITLE: &str = "The commit was not undone.";
    desk::spawn(async move {
        match repo.last_commit().await {
            Ok(Some(last)) if can_undo(&last, &commit) => {
                if open::is_here(&repo) {
                    committing::undo(repo, &last.commit);
                }
            }
            Ok(_) => notices::trouble(TITLE, "It is not the newest one any more, or it is at the remote by now."),
            Err(failure) => notices::failed(TITLE, &failure, &[]),
        }
    });
}

fn can_undo(last: &LastCommit, commit: &ObjectId) -> bool {
    last.commit.id == *commit && last.pushed != Pushed::Yes
}

/// Deletes a tag, and if the user wants it, the one at the remote as well.
pub(crate) fn delete_tag(repo: Repo, tag: TagName) {
    // One that was never sent is only here.
    let Some(remote) = tags::remote(&repo).filter(|_| !tags::waiting(&repo).contains(&tag)) else {
        doing::run_in(repo, Command::DeleteTag(tag, None));
        return;
    };
    let spot = open::Spot::of(&repo);
    let run = |at| {
        let (repo, command) = (repo.clone(), Command::DeleteTag(tag.clone(), at));
        move || doing::run_in(repo.clone(), command.clone())
    };
    let text = format!("It can go here alone, or at {remote} as well, where others may use it.");
    questions::ask(
        Question::new(format!("Delete the tag {tag}?"), text)
            .deleting("Delete it here", run(None))
            .deleting(format!("Delete it here and at {remote}"), run(Some(remote)))
            .of(spot),
    );
}

/// Goes to a commit without a branch, after a question if the settings want one.
pub(crate) fn check_out(repo: Repo, commit: ObjectId) {
    let spot = open::Spot::of(&repo);
    let title = format!("Check out {}?", commit.short());
    let command = Command::Switch { to: asya_for_git_core::Switch::Commit(commit), carry: None };
    if !desk::settings().prompts.check_out_commit {
        doing::run_in(repo, command);
        return;
    }
    let text =
        "Your files become as they were then, and no branch is checked out. Commits made there belong to no branch until you make one.";
    questions::ask(
        Question::new(title, text)
            .way("Check it out", move || doing::run_in(repo.clone(), command.clone()))
            .with_never_again(|settings| settings.prompts.check_out_commit = false)
            .of(spot),
    );
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use asya_for_git_model::Signature;

    use super::*;

    fn places(all: &[usize]) -> BTreeSet<usize> {
        all.iter().copied().collect()
    }

    fn id(place: usize) -> ObjectId {
        ObjectId::parse(&place.to_string().repeat(40)).unwrap()
    }

    fn order(chosen: &[usize], change: Change) -> Vec<Vec<usize>> {
        arranged(&places(chosen), change)
    }

    #[test]
    fn commits_go_over_another_one() {
        assert_eq!(order(&[3], Change::Before(1)), [[0], [3], [1], [2]]);
        assert_eq!(order(&[0], Change::Before(3)), [[1], [2], [0]], "down as well");
        assert_eq!(order(&[1, 3], Change::Before(0)), [[1], [3], [0], [2]], "they keep their order");
        assert_eq!(order(&[1, 2], Change::Before(2)), [[0], [1], [2]], "nothing moves");
    }

    #[test]
    fn what_becomes_one_is_picked_in_the_order_it_was_made() {
        assert_eq!(order(&[0, 3], Change::Onto(2)), [vec![1], vec![3, 2, 0]]);
        let ids: Vec<_> = (0..4).map(id).collect();
        let all = steps(&ids, &places(&[0, 3]), Change::Onto(2));
        assert_eq!(all, [Step::Pick(id(3)), Step::Squash(id(2)), Step::Squash(id(0)), Step::Pick(id(1))]);
    }

    #[test]
    fn only_one_gets_another_message() {
        let ids: Vec<_> = (0..2).map(id).collect();
        assert_eq!(steps(&ids, &places(&[1]), Change::Reword), [Step::Reword(id(1)), Step::Pick(id(0))]);
    }

    fn row(is_merge: bool, is_not_pushed: bool) -> CommitRow {
        let author = Signature {
            person: Person { name: "Mara".into(), email: "mara@boats.example".into() },
            time: SystemTime::UNIX_EPOCH,
            offset: 0,
        };
        let commit = Commit {
            id: id(1),
            parents: if is_merge { vec![id(2), id(3)] } else { vec![id(2)] },
            summary: "A bow".into(),
            body: String::new(),
            committer: author.clone(),
            author,
            co_authors: Vec::new(),
            tags: Vec::new(),
        };
        CommitRow { commit, is_not_pushed }
    }

    #[test]
    fn only_the_newest_commit_is_undone_and_only_while_nobody_has_it() {
        let last = |pushed| LastCommit { commit: row(false, true).commit, pushed };
        assert!(can_undo(&last(Pushed::No), &id(1)) && can_undo(&last(Pushed::NoRemote), &id(1)));
        assert!(!can_undo(&last(Pushed::Yes), &id(1)) && !can_undo(&last(Pushed::No), &id(2)));
    }

    #[test]
    fn without_a_remote_no_commit_is_at_one() {
        assert!(!is_pushed(&row(false, false), false), "nothing is marked there, and nobody is warned");
        assert!(is_pushed(&row(false, false), true) && !is_pushed(&row(false, true), true));
    }

    #[test]
    fn a_merge_is_told_before_a_message_is_asked_for() {
        assert_eq!(words_of_merge(&[row(false, true)]), None);
        let words = words_of_merge(&[row(false, true), row(true, true)]).unwrap();
        assert!(words.starts_with("1111111") && words.contains("is a merge"), "{words}");
    }

    #[test]
    fn a_reset_says_who_may_have_the_commits_and_that_it_can_be_taken_back() {
        let (alone, pushed) = (words_of_reset(1, false), words_of_reset(3, true));
        assert!(alone.starts_with("The commit after it leaves the branch.") && alone.contains("taken back") && !alone.contains("Others"));
        assert!(pushed.starts_with("The 3 commits after it leave the branch.") && pushed.contains("taken back"));
        assert!(pushed.contains("Others may have these commits"));
    }

    #[test]
    fn the_chosen_ones_are_followed_only_into_the_new_history() {
        let follow = Follow { seen: id(1), newest: None, count: 3, rows: vec![0] };
        assert_eq!(follow.fits(3, Some(&id(1))), Fit::NotYet, "it is the history of before");
        assert_eq!(follow.fits(2, Some(&id(2))), Fit::NotYet, "it is in the middle of it");
        assert_eq!(follow.fits(3, None), Fit::NotYet);
        assert_eq!(follow.fits(3, Some(&id(2))), Fit::Yes);
        let done = Follow { newest: Some(id(2)), ..follow };
        assert_eq!(done.fits(3, Some(&id(1))), Fit::NotYet);
        assert_eq!(done.fits(3, Some(&id(2))), Fit::Yes);
        assert_eq!(done.fits(3, Some(&id(3))), Fit::Over, "as many commits, but others");
    }

    #[test]
    fn an_amend_after_a_rewrite_moves_nothing() {
        let follow = || Some(Follow { seen: id(1), newest: Some(id(2)), count: 3, rows: vec![1] });
        // The list was searched: it took the places and had no use for them.
        let mut waits = follow();
        assert_eq!(taken(&mut waits, 3, Some(&id(2))), Some(vec![1]));
        assert_eq!((taken(&mut waits, 3, Some(&id(3))), &waits), (None, &None));
        // The history of the rewrite never arrived, only that of the amend.
        let mut waits = follow();
        assert_eq!((taken(&mut waits, 3, Some(&id(3))), &waits), (None, &None));
        assert_eq!(taken(&mut waits, 3, Some(&id(2))), None);
    }

    #[test]
    fn only_one_rewrite_runs_at_a_time() {
        let turn = Turn::take();
        assert!(turn.is_some() && Turn::take().is_none());
        drop(turn);
        assert!(Turn::take().is_some());
    }

    #[test]
    fn the_configuration_can_say_yes_in_several_words() {
        assert!(["true", "Yes", "on", "1", ""].into_iter().all(is_yes));
        assert!(!["false", "no", "off", "0"].into_iter().any(is_yes));
    }

    #[test]
    fn nobody_and_nothing_is_lost_in_a_joint_message() {
        let person = |name: &str| Person { name: name.into(), email: format!("{name}@boats.example") };
        let commit = |by: &str, summary: &str, body: &str| {
            let author = Signature { person: person(by), time: SystemTime::UNIX_EPOCH, offset: 0 };
            let (committer, co_authors) = (author.clone(), vec![person("ilse")]);
            Commit {
                id: id(1),
                parents: Vec::new(),
                summary: summary.into(),
                body: body.into(),
                author,
                committer,
                co_authors,
                tags: Vec::new(),
            }
        };
        let text = joined(&[commit("mara", "A bow", "Long."), commit("jon", "A mast", ""), commit("mara", "Sails", "White.")]);
        assert_eq!((text.summary.as_str(), text.description.as_str()), ("A bow", "Long.\n\nA mast\n\nSails\n\nWhite."));
        assert_eq!(text.co_authors, [person("ilse"), person("jon")]);
    }
}
