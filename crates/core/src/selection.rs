//! Which files and lines go into the next commit. Everything does until somebody takes it out, and what was chosen stays so while the files change:
//! lines are found again by what they say.

use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

use asya_for_git_git::{Part, Picked, ReadDiff, Wanted};
use asya_for_git_model::{Change, ChangeKind, DiffContent, Hunk, LineKind, RepoPath, Status};

/// A check box.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Tick {
    /// On.
    All,
    /// Half: some lines, or some files.
    Some,
    /// Off.
    Nothing,
}

/// Some lines of a file.
#[derive(Debug, Clone)]
struct Lines {
    diff: Arc<ReadDiff>,
    /// For each hunk the places of the chosen lines, in order.
    chosen: Vec<Vec<usize>>,
    /// Whether a line nobody has seen yet is chosen: as the file was before the first line was touched.
    new_ones: bool,
}

#[derive(Debug, Clone)]
enum Picking {
    Nothing,
    Lines(Lines),
}

/// What is chosen. What is not in it is chosen whole.
#[derive(Debug, Clone, Default)]
pub(crate) struct Selection {
    others: HashMap<RepoPath, Picking>,
    /// A file that appears is chosen, unless the user switched all off.
    new_files_out: bool,
    /// Shared, as a selection is copied for every list that is drawn.
    known: Arc<HashSet<RepoPath>>,
}

impl Selection {
    /// The files are these now.
    pub(crate) fn follow(&mut self, status: &Status) {
        let now: HashSet<_> = status.changes.iter().map(|change| change.path.clone()).collect();
        self.others.retain(|path, _| now.contains(path));
        if self.new_files_out {
            for path in now.difference(&self.known) {
                self.others.insert(path.clone(), Picking::Nothing);
            }
        }
        self.known = Arc::new(now);
        if self.known.is_empty() {
            self.new_files_out = false;
        }
    }

    pub(crate) fn tick(&self, path: &RepoPath) -> Tick {
        match self.others.get(path) {
            None => Tick::All,
            Some(Picking::Nothing) => Tick::Nothing,
            Some(Picking::Lines(_)) => Tick::Some,
        }
    }

    /// The check box for all.
    pub(crate) fn tick_all(&self, status: &Status) -> Tick {
        let chosen = status.changes.iter().filter(|change| self.tick(&change.path) == Tick::All).count();
        match chosen {
            0 if self.others.values().all(|picking| matches!(picking, Picking::Nothing)) => Tick::Nothing,
            all if all == status.changes.len() => Tick::All,
            _ => Tick::Some,
        }
    }

    pub(crate) fn set(&mut self, path: &RepoPath, is_chosen: bool) {
        if is_chosen {
            self.others.remove(path);
        } else {
            self.others.insert(path.clone(), Picking::Nothing);
        }
    }

    pub(crate) fn set_all(&mut self, status: &Status, is_chosen: bool) {
        self.others.clear();
        self.new_files_out = !is_chosen;
        if !is_chosen {
            self.others.extend(status.changes.iter().map(|change| (change.path.clone(), Picking::Nothing)));
        }
    }

    /// Chooses lines of this diff or takes them out. `lines` are places in a hunk; those that are the same on both sides are passed over.
    pub(crate) fn set_lines(&mut self, diff: &Arc<ReadDiff>, hunk: usize, lines: &[usize], is_chosen: bool) {
        if !diff.lines_can_be_chosen() {
            return;
        }
        let path = diff.file().path.clone();
        let hunks = hunks(diff);
        let was = self.tick(&path);
        let mut chosen = self.chosen(diff);
        let (Some(list), Some(there)) = (chosen.get_mut(hunk), hunks.get(hunk)) else { return };
        for &line in lines {
            if there.lines.get(line).is_none_or(|line| line.kind == LineKind::Context) {
                continue;
            }
            match list.binary_search(&line) {
                Err(at) if is_chosen => list.insert(at, line),
                Ok(at) if !is_chosen => drop(list.remove(at)),
                _ => {}
            }
        }
        let new_ones = match self.others.get(&path) {
            Some(Picking::Lines(lines)) => lines.new_ones,
            _ => was == Tick::All,
        };
        self.put(&path, Lines { diff: Arc::clone(diff), chosen, new_ones });
    }

    fn put(&mut self, path: &RepoPath, lines: Lines) {
        if lines.chosen.iter().all(Vec::is_empty) {
            self.others.insert(path.clone(), Picking::Nothing);
        } else if lines.chosen == every_line(hunks(&lines.diff)) {
            self.others.remove(path);
        } else {
            self.others.insert(path.clone(), Picking::Lines(lines));
        }
    }

    /// The chosen lines of this diff, for each hunk.
    pub(crate) fn chosen(&self, diff: &ReadDiff) -> Vec<Vec<usize>> {
        let hunks = hunks(diff);
        match self.others.get(&diff.file().path) {
            None => every_line(hunks),
            Some(Picking::Nothing) => vec![Vec::new(); hunks.len()],
            Some(Picking::Lines(lines)) if *lines.diff == *diff => lines.chosen.clone(),
            Some(Picking::Lines(lines)) => found_again(self::hunks(&lines.diff), &lines.chosen, hunks, lines.new_ones),
        }
    }

    /// The files of which only lines are chosen, with the diff these were chosen in.
    pub(crate) fn by_lines(&self) -> Vec<Arc<ReadDiff>> {
        let diff = |picking: &Picking| match picking {
            Picking::Lines(lines) => Some(Arc::clone(&lines.diff)),
            Picking::Nothing => None,
        };
        self.others.values().filter_map(diff).collect()
    }

    /// The file has another diff than before. Nothing is done for one whose lines are not chosen. If its lines can't be chosen any more, it is out: what the
    /// user took out must not go in unasked.
    pub(crate) fn follow_diff(&mut self, path: &RepoPath, diff: Option<&Arc<ReadDiff>>) {
        if !matches!(self.others.get(path), Some(Picking::Lines(_))) {
            return;
        }
        match diff.filter(|diff| diff.lines_can_be_chosen()) {
            Some(diff) => {
                let Some(Picking::Lines(lines)) = self.others.get(path) else { return };
                let (chosen, new_ones) = (self.chosen(diff), lines.new_ones);
                self.put(path, Lines { diff: Arc::clone(diff), chosen, new_ones });
            }
            None => self.set(path, false),
        }
    }

    /// What goes into the commit.
    pub(crate) fn picked(&self, status: &Status) -> Vec<Picked> {
        let pick = |change: &Change| {
            let part = match self.others.get(&change.path) {
                None => Part::Whole,
                Some(Picking::Nothing) => return None,
                Some(Picking::Lines(lines)) => Part::Lines(vec![((*lines.diff).clone(), lines.chosen.clone())]),
            };
            Some(Picked { file: Wanted::from(change), part })
        };
        status.changes.iter().filter(|change| change.kind != ChangeKind::Conflicted).filter_map(pick).collect()
    }
}

fn hunks(diff: &ReadDiff) -> &[Hunk] {
    match &diff.file().content {
        DiffContent::Text { hunks, .. } => hunks,
        _ => &[],
    }
}

fn every_line(hunks: &[Hunk]) -> Vec<Vec<usize>> {
    let changed = |hunk: &Hunk| (0..hunk.lines.len()).filter(|&line| hunk.lines[line].kind != LineKind::Context).collect();
    hunks.iter().map(changed).collect()
}

/// Which of the lines with one text were chosen, and how many of them were found.
type Known = (Vec<bool>, usize);

/// The same lines in another diff of the file. A line is the same if it says the same, was added or deleted as before, and is as many-th of its kind.
fn found_again<'a>(old: &'a [Hunk], chosen: &[Vec<usize>], new: &'a [Hunk], new_ones: bool) -> Vec<Vec<usize>> {
    // For each text whether each of its lines was chosen, and how many of them were found.
    let mut before = HashMap::<(LineKind, &'a [u8]), Known>::new();
    for (number, hunk) in old.iter().enumerate() {
        for (place, line) in hunk.lines.iter().enumerate().filter(|(_, line)| line.kind != LineKind::Context) {
            let is_chosen = chosen.get(number).is_some_and(|list| list.binary_search(&place).is_ok());
            before.entry((line.kind, &line.bytes)).or_default().0.push(is_chosen);
        }
    }
    let mut found = Vec::with_capacity(new.len());
    for hunk in new {
        let mut places = Vec::new();
        for (place, line) in hunk.lines.iter().enumerate().filter(|(_, line)| line.kind != LineKind::Context) {
            let is_chosen = match before.get_mut(&(line.kind, line.bytes.as_slice())) {
                Some((states, count)) => {
                    *count += 1;
                    states.get(*count - 1).copied().unwrap_or(new_ones)
                }
                None => new_ones,
            };
            if is_chosen {
                places.push(place);
            }
        }
        found.push(places);
    }
    found
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, DiffLine, EndOfLine, Head, LineNumbers, Tracking};
    use proptest::prelude::*;

    use super::*;

    fn status(names: &[&str]) -> Status {
        let change = |name: &&str| Change {
            path: RepoPath::new(*name).unwrap(),
            from: None,
            kind: ChangeKind::Modified,
            tracking: Tracking::Tracked,
            conflict: None,
            submodule: None,
            staged: false,
        };
        Status {
            head: Head::Unborn(BranchName::new("main").unwrap()),
            upstream: None,
            changes: names.iter().map(change).collect(),
            cut_off: None,
            operation: None,
        }
    }

    fn path(name: &str) -> RepoPath {
        RepoPath::new(name).unwrap()
    }

    /// `+a`, `-b`, ` c`
    fn hunk(lines: &[&str]) -> Hunk {
        let line = |text: &&str| DiffLine {
            kind: match text.as_bytes()[0] {
                b'+' => LineKind::Added,
                b'-' => LineKind::Deleted,
                _ => LineKind::Context,
            },
            numbers: LineNumbers { old: None, new: None },
            bytes: text.as_bytes()[1..].to_vec(),
            end: EndOfLine::Lf,
        };
        Hunk { old: (1, 1), new: (1, 1), heading: Vec::new(), lines: lines.iter().map(line).collect() }
    }

    #[test]
    fn everything_is_chosen_until_it_is_taken_out() {
        let (mut selection, files) = (Selection::default(), status(&["a", "b"]));
        selection.follow(&files);
        assert_eq!(selection.tick_all(&files), Tick::All);
        selection.set(&path("a"), false);
        assert_eq!((selection.tick(&path("a")), selection.tick_all(&files)), (Tick::Nothing, Tick::Some));
        assert_eq!(selection.picked(&files).len(), 1);
        selection.set(&path("b"), false);
        assert_eq!(selection.tick_all(&files), Tick::Nothing);
        selection.set_all(&files, true);
        assert_eq!(selection.tick_all(&files), Tick::All);
    }

    #[test]
    fn what_was_taken_out_stays_out_and_new_files_go_with_the_box_for_all() {
        let mut selection = Selection::default();
        selection.follow(&status(&["a", "b"]));
        selection.set(&path("a"), false);
        selection.follow(&status(&["a", "b", "c"]));
        assert_eq!((selection.tick(&path("a")), selection.tick(&path("c"))), (Tick::Nothing, Tick::All));
        selection.set_all(&status(&["a", "b", "c"]), false);
        selection.follow(&status(&["a", "b", "c", "d"]));
        assert_eq!(selection.tick(&path("d")), Tick::Nothing);
        selection.follow(&status(&[]));
        selection.follow(&status(&["a"]));
        assert_eq!(selection.tick(&path("a")), Tick::All, "a file that was committed begins anew");
    }

    #[test]
    fn a_conflict_is_never_part_of_a_commit() {
        let mut files = status(&["a", "b"]);
        files.changes[0].kind = ChangeKind::Conflicted;
        assert_eq!(Selection::default().picked(&files).len(), 1);
    }

    #[test]
    fn lines_are_found_again_by_what_they_say() {
        let old = [hunk(&[" x", "-one", "+two", "+two"])];
        let new = [hunk(&[" w", "+new"]), hunk(&[" x", "-one", "+two", "+two", "+two"])];
        let chosen = [vec![1, 3]];
        assert_eq!(found_again(&old, &chosen, &new, false), [vec![], vec![1, 3]]);
        assert_eq!(found_again(&old, &chosen, &new, true), [vec![1], vec![1, 3, 4]]);
    }

    proptest! {
        #[test]
        fn in_the_same_lines_the_same_ones_are_found(lines in prop::collection::vec("[-+ ][ab]{0,2}", 1..30), bits in any::<u32>()) {
            let lines: Vec<&str> = lines.iter().map(String::as_str).collect();
            let hunks = [hunk(&lines)];
            let some = |all: Vec<usize>| all.into_iter().filter(|line| (bits >> line) & 1 == 1).collect::<Vec<_>>();
            let chosen: Vec<_> = every_line(&hunks).into_iter().map(some).collect();
            prop_assert_eq!(found_again(&hunks, &chosen, &hunks, false), chosen.clone());
            prop_assert_eq!(found_again(&hunks, &chosen, &hunks, true), chosen);
        }
    }
}
