//! Changing commits that are made already: another order, several as one, another message, or the branch at an older one. The core does it
//! ([`Command::Rewrite`], [`Command::Reset`]); here is what it is asked for, and what the user is asked before.

use std::{
    collections::BTreeSet,
    sync::{Mutex, PoisonError},
};

use asya_for_git_core::{Carry, Command, CommitRow, History, Repo, ResetKind, Step};
use asya_for_git_model::{BranchName, Commit, CommitText, Failure, FailureKind, ObjectId, Person, RemoteName, TagName};

use crate::{
    desk, doing, notices, open,
    questions::{self, Question},
};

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
    count: usize,
    rows: Vec<usize>,
}

static WORDING: Mutex<Option<Wording>> = Mutex::new(None);
static FOLLOW: Mutex<Option<Follow>> = Mutex::new(None);

/// The message that the dialog is for.
pub(crate) fn wording() -> Option<Wording> {
    WORDING.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// Which rows are to be chosen now that the history is this one. Only once.
pub(crate) fn followed(before: Option<&ObjectId>, now: &History) -> Option<Vec<usize>> {
    let follow = FOLLOW.lock().unwrap_or_else(PoisonError::into_inner).take()?;
    (before == Some(&follow.seen) && now.count() == follow.count && now.id(0) != before).then_some(follow.rows)
}

impl Work {
    fn run(self, message: Option<CommitText>) {
        *FOLLOW.lock().unwrap_or_else(PoisonError::into_inner) = Some(self.follow);
        doing::run_in(self.repo, Command::Rewrite { base: self.base, seen: self.seen, steps: self.steps, message });
    }
}

impl Wording {
    /// Makes the commits again with this message.
    pub(crate) fn finish(self, summary: &str, description: &str) {
        let text = CommitText { summary: summary.trim().to_owned(), description: description.to_owned(), ..self.text };
        self.work.run(Some(text));
    }
}

/// Changes the commits at these places. What others have already is asked about, and a new message is asked for.
pub(crate) fn begin(repo: Repo, history: History, places: BTreeSet<usize>, change: Change) {
    let depth = depth(&places, change);
    let ids: Vec<_> = (0..depth).filter_map(|place| history.id(place).cloned()).collect();
    let order = arranged(&places, change);
    let is_same = change != Change::Reword && order.iter().flatten().copied().eq(0..depth) && order.len() == depth;
    let (Some(seen), false) = (ids.first().cloned().filter(|_| ids.len() == depth && !places.is_empty()), is_same) else { return };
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
    let follow = Follow { seen: seen.clone(), count: history.count() - (depth - order.len()), rows };
    let work = Work { repo, base, seen, steps: steps(&ids, &places, change), follow };
    desk::spawn(async move {
        if let Err(failure) = ask(work, &history, &places, change, depth).await {
            notices::failed("The commits were not changed.", &failure, &[]);
        }
    });
}

async fn at(repo: &Repo, history: &History, place: usize) -> Result<CommitRow, Failure> {
    let row = repo.commits(history, place, 1).await?.into_iter().next();
    row.ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))
}

async fn ask(work: Work, history: &History, places: &BTreeSet<usize>, change: Change, depth: usize) -> Result<(), Failure> {
    // Whoever has a commit has all before it: if the oldest one is only here, all of them are.
    let is_pushed = !at(&work.repo, history, depth - 1).await?.is_not_pushed;
    let (title, button, named) = match change {
        Change::Before(_) => {
            if is_pushed {
                questions::ask(question_of_pushed(work));
            } else {
                notices::action_begins();
                work.run(None);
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
    let mut commits = Vec::with_capacity(named.len());
    for place in named {
        commits.push(at(&work.repo, history, place).await?.commit);
    }
    let wording = Wording { title, button, text: joined(&commits), is_pushed, work };
    *WORDING.lock().unwrap_or_else(PoisonError::into_inner) = Some(wording);
    open::want("commit-message", "");
    Ok(())
}

fn question_of_pushed(work: Work) -> Question {
    let spot = open::Spot::of(&work.repo);
    let text = "They are at the remote already. They are made again with other ids, so the next push has to replace those there, and whoever works on them has to fetch anew.";
    Question::new("Change commits that others may have?", text).way("Change them", move || work.clone().run(None)).of(spot)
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

/// Moves the branch to an older commit, after the question what becomes of the changes since.
pub(crate) fn reset(repo: Repo, to: ObjectId, seen: ObjectId) {
    let spot = open::Spot::of(&repo);
    let branch = repo.branch().map_or_else(|| "what is checked out".to_owned(), |name| name.to_string());
    let run = |kind| {
        let (repo, to, seen) = (repo.clone(), to.clone(), seen.clone());
        move || doing::run_in(repo.clone(), Command::Reset { to: to.clone(), seen: seen.clone(), kind })
    };
    let text = "The commits after it leave the branch. What they changed can stay in your files as changes, or go with them: then your files are as that commit has them, and changes that are not committed go too.";
    questions::ask(
        Question::new(format!("Reset {branch} to {}?", to.short()), text)
            .way("Keep the changes", run(ResetKind::Mixed))
            .deleting("Discard the changes", run(ResetKind::Hard))
            .of(spot),
    );
}

/// Copies commits, the oldest first, to another branch, which is checked out for it.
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

/// Deletes a tag, and if the user wants it, the one at the remote as well.
pub(crate) fn delete_tag(repo: Repo, tag: TagName) {
    let remotes = repo.remotes();
    let usual = remotes.iter().find(|remote| remote.name == RemoteName::origin()).or(remotes.first());
    let Some(remote) = usual.map(|remote| remote.name.clone()) else {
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
