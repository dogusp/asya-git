//! The History tab: which commits are chosen, what is said of them, and comparing with another branch (docs/DESIGN.md §3). Without Qt;
//! `bridge/commit_list.rs`, `bridge/commit_details.rs` and `bridge/branch_choices.rs` show it.

pub(crate) mod rewriting;

use std::{
    collections::{BTreeSet, HashSet},
    sync::{Mutex, PoisonError},
};

use asya_for_git_core::{Ahead, BranchList, BranchRow, CommitRow, MergePreview};
use asya_for_git_model::{Commit, ObjectId, RefName, SignatureState};

use crate::{
    commands::{CommandId, Handler, Table},
    doing,
    hub::Hub,
    rows, shown,
};

/// The branch that is compared with what is checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Other {
    pub(crate) reference: RefName,
    /// For people.
    pub(crate) name: String,
}

/// Which commits are looked at.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Chosen {
    Nothing,
    One(Box<CommitRow>),
    /// They follow one another: what all of them did together.
    Several {
        newest: ObjectId,
        oldest: ObjectId,
        count: usize,
    },
    /// They don't, so there is no joint diff.
    Apart(usize),
    /// So many follow one another in the list. Whether they have a joint diff is being looked at, or can't be told: `why`.
    Unclear {
        count: usize,
        why: Option<String>,
    },
}

/// What the parts of the tab tell each other.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Told {
    Chosen(Chosen),
    /// Compare with this one, or end comparing.
    Compare(Option<Other>),
}

static TOLD: Hub<Told> = Hub::new();

pub(crate) fn told() -> &'static Hub<Told> {
    &TOLD
}

/// What is chosen now, for who comes later than the news of it.
static CHOSEN: Mutex<Chosen> = Mutex::new(Chosen::Nothing);

pub(crate) fn choose(chosen: Chosen) {
    CHOSEN.lock().unwrap_or_else(PoisonError::into_inner).clone_from(&chosen);
    TOLD.tell(&Told::Chosen(chosen));
}

pub(crate) fn chosen() -> Chosen {
    CHOSEN.lock().unwrap_or_else(PoisonError::into_inner).clone()
}

/// The window does these: it goes to the tab, asks for the branch, or searches in the diff.
pub(crate) fn add_to(table: &mut Table) {
    for id in [CommandId::Find, CommandId::History, CommandId::CompareToBranch] {
        table.handle(id, Handler::Window);
    }
}

/// The rows of a list that are chosen. Each is a place in the list.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Choice {
    rows: BTreeSet<usize>,
    /// Where a range begins.
    from: usize,
}

impl Choice {
    pub(crate) fn of(rows: impl IntoIterator<Item = usize>) -> Self {
        let rows: BTreeSet<_> = rows.into_iter().collect();
        Self { from: rows.first().copied().unwrap_or(0), rows }
    }

    pub(crate) fn only(&mut self, row: usize) {
        *self = Self::of([row]);
    }

    /// One more, or one less. The last one stays.
    pub(crate) fn toggle(&mut self, row: usize) {
        self.from = row;
        if !self.rows.insert(row) && self.rows.len() > 1 {
            self.rows.remove(&row);
        }
    }

    pub(crate) fn range(&mut self, row: usize) {
        self.rows = (self.from.min(row)..=self.from.max(row)).collect();
    }

    pub(crate) fn has(&self, row: usize) -> bool {
        self.rows.contains(&row)
    }

    pub(crate) fn rows(&self) -> &BTreeSet<usize> {
        &self.rows
    }
}

/// Whether these places in the history follow one another.
pub(crate) fn follow_each_other(places: &[usize]) -> bool {
    places.windows(2).all(|pair| pair[0] + 1 == pair[1])
}

/// Whether each of these commits, the newest first, is made on the one under it. Only then what they did together is what lies between the ends: in a
/// list by time, commits of branches that were worked on at once stand among each other.
pub(crate) fn is_one_line(commits: &[Commit]) -> bool {
    commits.windows(2).all(|pair| pair[0].parents.first() == Some(&pair[1].id))
}

/// Whether the commits over the oldest chosen one are exactly those that came after it. Then what lies between the ends is what the chosen ones did, whatever
/// lines of history they are of.
pub(crate) fn are_all<'a>(above: &HashSet<&ObjectId>, mut after: impl ExactSizeIterator<Item = &'a ObjectId>) -> bool {
    after.len() == above.len() && after.all(|id| above.contains(id))
}

/// Whether a commit is what somebody looks for: by its message, its people, its tags, or the beginning of its id.
pub(crate) fn fits(commit: &Commit, words: &str) -> bool {
    let words = words.trim().to_lowercase();
    let has = |text: &str| text.to_lowercase().contains(&words);
    let is_by = |person: &asya_for_git_model::Person| has(&person.name) || has(&person.email);
    has(&commit.summary)
        || has(&commit.body)
        || is_by(&commit.author.person)
        || commit.co_authors.iter().any(is_by)
        || commit.tags.iter().any(|tag| has(&tag.to_string()))
        || (words.len() >= 4 && commit.id.as_str().starts_with(&words))
}

/// What a screen reader says of a row.
pub(crate) fn spoken(row: &CommitRow, when: &str) -> String {
    let commit = &row.commit;
    let tags: Vec<_> = commit.tags.iter().map(ToString::to_string).collect();
    let parts = [
        Some(summary(commit)),
        Some(format!("{}, {when}", shown::line(&commit.author.person.name))),
        (!tags.is_empty()).then(|| format!("tagged {}", tags.join(", "))),
        row.is_not_pushed.then(|| "not pushed yet".to_owned()),
    ];
    parts.into_iter().flatten().collect::<Vec<_>>().join(", ")
}

/// As it is shown: what can't be seen in it is written out.
pub(crate) fn summary(commit: &Commit) -> String {
    if commit.summary.trim().is_empty() { "(no message)".to_owned() } else { shown::line(&commit.summary) }
}

/// The signature in words, and whether it is something to look after. Nothing is said where there is none.
pub(crate) const fn signature(state: SignatureState) -> (&'static str, bool) {
    match state {
        SignatureState::None => ("", false),
        SignatureState::Good => ("Signed, and the key is trusted", false),
        SignatureState::Unknown => ("Signed with a key that nobody vouched for", false),
        SignatureState::Bad => ("The signature is not good", true),
        SignatureState::Unchecked => ("Signed, but it can't be checked here", false),
    }
}

/// What a merge would do.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Foresight {
    pub(crate) text: String,
    /// It can be begun.
    pub(crate) is_possible: bool,
    /// It needs the user.
    pub(crate) warns: bool,
}

/// What is said at the foot while comparing. `here` is what is checked out.
pub(crate) fn foresight(ahead: &Ahead, other: &str, here: &str) -> Foresight {
    let say = |text: String, is_possible, warns| Foresight { text, is_possible, warns };
    if ahead.behind == 0 && ahead.preview != MergePreview::Unrelated {
        return say(format!("{here} has everything of {other} already."), false, false);
    }
    if !ahead.in_the_way.is_empty() {
        let files = doing::files(ahead.in_the_way.len());
        return say(format!("{files} that Git does not know would be written over: {}.", names(&ahead.in_the_way)), false, true);
    }
    let come = doing::commits(ahead.behind as usize);
    match &ahead.preview {
        MergePreview::Clean(_) => say(format!("{come} from {other}, no conflicts."), true, false),
        MergePreview::Conflicts { files, .. } if files.is_empty() => say(format!("{come} from {other}, with conflicts."), true, true),
        MergePreview::Conflicts { files, .. } => {
            let verb = if files.len() == 1 { "needs" } else { "need" };
            say(format!("{come} from {other}. {} {verb} your decision: {}.", doing::files(files.len()), names(files)), true, true)
        }
        MergePreview::Unrelated => say(format!("{other} and {here} have no commit in common."), false, true),
    }
}

/// The first three, and how many more.
fn names(files: &[asya_for_git_model::RepoPath]) -> String {
    let first: Vec<_> = files.iter().take(3).map(ToString::to_string).collect();
    let more = files.len() - first.len();
    if more == 0 { first.join(", ") } else { format!("{} and {more} more", first.join(", ")) }
}

/// A branch to compare with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct BranchChoice {
    pub(crate) group: &'static str,
    pub(crate) branch: BranchRow,
}

impl rows::Row for BranchChoice {
    type Key = String;

    fn key(&self) -> String {
        self.branch.name.clone()
    }
}

/// All but the one that is checked out. Each stands once.
pub(crate) fn choices(list: BranchList) -> Vec<BranchChoice> {
    let mut seen = std::collections::HashSet::new();
    let groups = [("Default branch", list.default.into_iter().collect()), ("Recent", list.recent), ("Other", list.other)];
    let rows = groups
        .into_iter()
        .flat_map(|(group, rows): (_, Vec<BranchRow>)| rows.into_iter().map(move |branch| BranchChoice { group, branch }));
    rows.filter(|row| !row.branch.is_current && seen.insert(row.branch.reference.clone())).collect()
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use asya_for_git_model::{BranchName, Person, RepoPath, Signature, TagName};

    use super::*;

    fn commit() -> Commit {
        let person = Person { name: "Mara".into(), email: "mara@boats.example".into() };
        let author = Signature { person, time: SystemTime::UNIX_EPOCH, offset: 0 };
        Commit {
            id: ObjectId::parse(&"7c41".repeat(10)).unwrap(),
            parents: Vec::new(),
            summary: "A longer bow".into(),
            body: "It cuts the waves.".into(),
            committer: author.clone(),
            author,
            co_authors: vec![Person { name: "Ilse".into(), email: "ilse@boats.example".into() }],
            tags: vec![TagName::new("v1.2").unwrap()],
        }
    }

    fn rows(choice: &Choice) -> Vec<usize> {
        choice.rows().iter().copied().collect()
    }

    #[test]
    fn commits_are_chosen_as_in_every_list() {
        let mut choice = Choice::default();
        choice.only(4);
        choice.range(6);
        assert_eq!(rows(&choice), [4, 5, 6]);
        choice.range(2);
        assert_eq!(rows(&choice), [2, 3, 4], "a range begins where it began");
        choice.toggle(3);
        choice.toggle(9);
        assert_eq!(rows(&choice), [2, 4, 9]);
        choice.only(1);
        choice.toggle(1);
        assert_eq!(rows(&choice), [1], "one is always chosen");
        assert!(choice.has(1) && !choice.has(2));
    }

    #[test]
    fn only_neighbours_have_a_joint_diff() {
        assert!(follow_each_other(&[3, 4, 5]) && follow_each_other(&[3]) && follow_each_other(&[]));
        assert!(!follow_each_other(&[3, 5]));
    }

    #[test]
    fn chosen_commits_are_all_that_came_after_the_oldest() {
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).unwrap();
        let (a, b, c) = (id("a"), id("b"), id("c"));
        let above = HashSet::from([&a, &b]);
        assert!(are_all(&above, [&b, &a].into_iter()), "in any order");
        assert!(!are_all(&above, [&a].into_iter()), "one of them is of another line");
        assert!(!are_all(&above, [&a, &b, &c].into_iter()), "a merge brought one that is not chosen");
        assert!(!are_all(&above, [&a, &c].into_iter()));
    }

    #[test]
    fn commits_of_branches_beside_each_other_have_no_joint_diff() {
        let made = |digit: &str, parents: &[&str]| Commit {
            id: ObjectId::parse(&digit.repeat(40)).unwrap(),
            parents: parents.iter().map(|digit| ObjectId::parse(&digit.repeat(40)).unwrap()).collect(),
            ..commit()
        };
        assert!(is_one_line(&[made("a", &["b"]), made("b", &["c"]), made("c", &[])]));
        assert!(!is_one_line(&[made("a", &["c"]), made("b", &["c"])]), "both are made on a third one");
        assert!(is_one_line(&[made("a", &["b", "d"]), made("b", &["c"])]), "a merge and what it was made on");
        assert!(!is_one_line(&[made("a", &["b", "d"]), made("d", &["c"])]), "a merge and what came in by it");
        assert!(is_one_line(&[made("a", &[])]) && is_one_line(&[]));
    }

    #[test]
    fn a_commit_is_found_by_all_that_is_shown_of_it() {
        for words in ["LONGER", " waves ", "mara", "ilse@", "v1", "7c417c"] {
            assert!(fits(&commit(), words), "{words}");
        }
        assert!(!fits(&commit(), "7c4") && !fits(&commit(), "stern"));
    }

    #[test]
    fn a_row_is_read_out() {
        let row = CommitRow { commit: commit(), is_not_pushed: true };
        assert_eq!(spoken(&row, "1 day ago"), "A longer bow, Mara, 1 day ago, tagged v1.2, not pushed yet");
        let empty = Commit { summary: " ".into(), ..commit() };
        assert_eq!(summary(&empty), "(no message)");
        let odd = Commit { summary: "bow\u{202e}".into(), ..commit() };
        assert_eq!(summary(&odd), "bow\\u{202e}");
    }

    #[test]
    fn a_merge_is_foreseen() {
        let tree = || ObjectId::parse(&"a".repeat(40)).unwrap();
        let file = |name: &str| RepoPath::new(name).unwrap();
        let say = |behind, preview, in_the_way| {
            let seen = foresight(&Ahead { ahead: 1, behind, preview, in_the_way }, "bow", "main");
            (seen.text, seen.is_possible, seen.warns)
        };
        assert_eq!(say(0, MergePreview::Clean(tree()), vec![]), ("main has everything of bow already.".into(), false, false));
        assert_eq!(say(3, MergePreview::Clean(tree()), vec![]), ("3 commits from bow, no conflicts.".into(), true, false));
        let conflicts = |files| MergePreview::Conflicts { tree: tree(), files };
        assert_eq!(say(1, conflicts(vec![]), vec![]), ("1 commit from bow, with conflicts.".into(), true, true));
        assert_eq!(
            say(1, conflicts(["a", "b", "c", "d"].map(file).into()), vec![]).0,
            "1 commit from bow. 4 files need your decision: a, b, c and 1 more."
        );
        assert_eq!(
            say(1, MergePreview::Clean(tree()), vec![file("a")]),
            ("1 file that Git does not know would be written over: a.".into(), false, true)
        );
        assert_eq!(say(0, MergePreview::Unrelated, vec![]), ("bow and main have no commit in common.".into(), false, true));
    }

    #[test]
    fn the_branch_that_is_out_is_no_choice() {
        let branch = |name: &str, is_current| BranchRow {
            reference: BranchName::new(name).unwrap().to_ref(),
            name: name.into(),
            local: None,
            tip: commit().id,
            committed: SystemTime::UNIX_EPOCH,
            upstream: None,
            is_current,
            elsewhere: None,
            has_stash: false,
        };
        let list = BranchList {
            default: Some(branch("main", false)),
            recent: vec![branch("main", false), branch("bow", true), branch("stern", false)],
            other: vec![branch("keel", false)],
        };
        let found: Vec<_> = choices(list).into_iter().map(|row| (row.group, row.branch.name)).collect();
        assert_eq!(found, [("Default branch", "main".into()), ("Recent", "stern".into()), ("Other", "keel".into())]);
    }
}
