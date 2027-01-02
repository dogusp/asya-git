//! Solving a conflict.
//!
//! *Can lose*: what stands in the file, where somebody may have solved a part already. It is behind an [`Undo`](super::Undo), which brings it back together with
//! the conflict as long as the same merge or the like waits at the same step.
//! *Cut off*: the file is as it was, or it is in that. Solving and taking it back can both be begun again wherever they ended.
//!
//! Git has ways back of its own, and none is enough: `git checkout --merge` makes the file anew and with it throws away what somebody typed into it, and the
//! stages it needs for that are gone from the index after the next `read-tree`. So both are kept in the record.

use std::{collections::HashMap, fs, path::Path};

use asya_for_git_model::{Failure, FailureKind, ObjectId, OperationKind, RepoPath, Status};

use super::{
    Control, Course, KeptFrom, Takes,
    discard::{bring, without_empty_folders},
    index::{Entry, SUBMODULE, Strictness},
    keep::{Kept, Record, Solve, Stand},
    met, portions,
};
use crate::{
    Repository,
    bytes::{self, Malformed},
    failure::of_system,
    run::Folder,
};

/// One of the two versions. In a rebase "ours" is what the commits are made after, and "theirs" the commit of the user that is made again.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    /// That of what is checked out.
    Ours,
    /// That of what comes in.
    Theirs,
}

/// What became of files that were to be marked as solved.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Solved {
    /// These still have the marks of a conflict in them and were left as they are. The user has to be asked.
    pub marks: Vec<RepoPath>,
    /// The folders of these submodules are empty, or this system can't have a file of this name, so there is nothing to take as it stands. They are still in conflict: a side has to be chosen for each
    /// ([`Repository::solve_with`]).
    pub not_here: Vec<RepoPath>,
    /// Takes the others back: they are in conflict again then. None if there are no others.
    pub undo: Option<u64>,
}

/// The three versions of a file in conflict: what both began with, ours and theirs. One that is not there is none.
type Stages = [Entry; 3];
const LINK: u32 = 0o120_000;

impl Repository {
    /// Takes one side of a file whole. If that side deleted it, it goes. The answer is the number of the [`Undo`](super::Undo) that brings back the file as it was and
    /// the conflict; what is solved one after the other shares it, each in a commit of its own in the order they were solved, and comes back the last first.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if the file is not in conflict any more, `WouldOverwrite` if a folder stands in its place. Whatever fails, the file is still in conflict.
    pub async fn solve_with(&self, file: &RepoPath, side: Side, control: &Control) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        let only = std::slice::from_ref(file);
        in_conflict(&status, only)?;
        let root = self.layout().root.clone().ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
        // None for a name that this system can't have. Of such a one only the index knows.
        let place = match bytes::in_folder(&root, file) {
            None if !bytes::has_no_such_name(file) => return Err(Failure::new(FailureKind::AccessDenied(root))),
            place => place,
        };
        let stages = course.stages(only).await?;
        let wanted = if side == Side::Ours { 1 } else { 2 };
        let entry = stages.get(file).and_then(|stages| stages[wanted].clone());
        let is_submodule = place.is_some() && matches!(entry, Some((SUBMODULE, _)));
        let is_folder = place.as_ref().is_some_and(|place| place.symlink_metadata().is_ok_and(|found| found.is_dir()));
        // A folder took its place, or a file that of its folder.
        let is_taken = || met(&root, file).is_some_and(|found| found != *file || is_folder);
        if place.is_some() && !is_submodule && entry.is_some() && is_taken() {
            return Err(Failure::new(FailureKind::WouldOverwrite(vec![file.clone()])));
        }
        let space = course.space()?;
        if place.is_some() {
            course.make_ready(space.path(), &[(file.clone(), entry.clone())].into()).await?;
        }
        let (was, _) = course.on_disk(only).await?;
        let kept = course.keep_conflicts(&status, &stages, &was, vec![(file.clone(), entry.clone())]).await?;

        // The conflict goes last. Until the file is right, going on would take one with marks in it. Only a submodule needs the index first.
        let solving = async {
            if place.is_none() {
                let strictness = Strictness::of([(file, &entry)])?;
                return course.put_lines(strictness, course.lines_of(&[(file.clone(), entry.clone())].into())).await;
            }
            if is_submodule {
                course.put_entries(&[(file.clone(), entry.clone())].into()).await?;
                return course.bring_submodule(file).await;
            }
            if entry.is_some() || !is_folder {
                course.put_file(space.path(), &root, file, entry.as_ref()).await?;
            }
            course.put_entries(&[(file.clone(), entry.clone())].into()).await
        };
        if let Err(failure) = solving.await {
            let is_back = course.put_stages(&stages).await.is_ok();
            if is_back && course.on_disk(only).await.is_ok_and(|(now, _)| now == was) {
                // If this fails, the record says more than was done, and that harms nothing.
                let _ = course.drop_last(kept).await;
            }
            return Err(failure);
        }
        Ok(kept.number)
    }

    /// Takes the files as they stand on the disk; one that is gone is deleted. With `anyway` also those that still have marks in them.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if one of them is not in conflict any more.
    pub async fn mark_solved(&self, files: &[RepoPath], anyway: bool, control: &Control) -> Result<Solved, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.status().await?;
        in_conflict(&status, files)?;
        let marked = |file: &RepoPath| {
            let change = status.changes.iter().find(|change| change.path == *file);
            change.and_then(|change| change.conflict).and_then(|conflict| conflict.marks).is_some_and(|marks| marks > 0)
        };
        let (marks, good): (Vec<_>, Vec<_>) = files.iter().cloned().partition(|file| !anyway && marked(file));
        let mut solved = Solved { marks, ..Solved::default() };
        if good.is_empty() {
            return Ok(solved);
        }
        let (mut was, stays) = course.on_disk(&good).await?;
        // The folder of a submodule that was not fetched says nothing, and neither does the disk of a name that it can't have. So a side has to be chosen.
        was.retain(|file, _| !stays.contains(file));
        if !was.is_empty() {
            let stages = course.stages(&good).await?;
            let after = was.iter().map(|(file, entry)| (file.clone(), entry.clone())).collect();
            let kept = course.keep_conflicts(&status, &stages, &was, after).await?;
            solved.undo = Some(kept.number);
            if let Err(failure) = course.put_entries(&was).await {
                if course.put_stages(&stages).await.is_ok() {
                    let _ = course.drop_last(kept).await;
                }
                return Err(failure);
            }
        }
        solved.not_here = stays;
        Ok(solved)
    }
}

impl Course<'_> {
    /// The stages of these files in the user's index. One that is not in conflict is not there.
    pub(super) async fn stages(&self, files: &[RepoPath]) -> Result<HashMap<RepoPath, Stages>, Failure> {
        let mut all: HashMap<RepoPath, Stages> = HashMap::new();
        for names in portions(files) {
            let command = self.repository.command("ls-files").options(&["--unmerged", "-z"]);
            let answer = names.iter().fold(command, crate::run::Command::path).done().await?;
            for (stage, file, entry) in parse_stages(&answer.stdout)? {
                all.entry(file).or_default()[stage] = entry;
            }
        }
        Ok(all)
    }

    /// Keeps the conflicts and the files as they stand on the disk, before they are solved with `files`.
    async fn keep_conflicts(
        &self,
        status: &Status,
        stages: &HashMap<RepoPath, Stages>,
        was: &HashMap<RepoPath, Entry>,
        files: Vec<(RepoPath, Entry)>,
    ) -> Result<Kept, Failure> {
        let mut named = HashMap::new();
        for (file, _) in &files {
            let found = stages.get(file).ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))?;
            for (name, entry) in names_of_stages(file)?.into_iter().zip(found) {
                named.insert(name, entry.clone());
            }
        }
        // As commits from the start: a record of trees would make one for each of them every time it is written.
        let stages = self.held(&self.tree_from(&named).await?).await?;
        let held = self.held(&self.tree_from(was).await?).await?;
        let solve = Solve { at: place_of(status), stages, held: held.clone(), files };
        // Many files are solved one after the other. As one record they don't push out what was done before. Those of another step or another merge can't come
        // back any more, and they would hide these.
        let is_same = |kept: &Kept| kept.record.solves.last().is_some_and(|last| last.at == solve.at);
        if let Some(mut kept) = self.newest(Takes::Solve).await?.filter(is_same) {
            if !kept.record.files.iter().any(|stand| stand.id == held) {
                kept.record.files.push(Stand { of: KeptFrom::Solving, id: held, beside: Vec::new() });
            }
            kept.record.solves.push(solve);
            self.rewrite_record(&mut kept).await?;
            return Ok(kept);
        }
        let mut record = Record::new(self, Takes::Solve);
        record.files.push(Stand { of: KeptFrom::Solving, id: held, beside: Vec::new() });
        record.solves.push(solve);
        record.finished = true;
        self.keep(record).await
    }

    /// Takes the last solving out of a record: it is taken back, or it never was.
    async fn drop_last(&self, mut kept: Kept) -> Result<(), Failure> {
        let Some(last) = kept.record.solves.pop() else { return Ok(()) };
        if !kept.record.solves.iter().any(|other| other.held == last.held) {
            kept.record.files.retain(|stand| stand.id != last.held);
        }
        if kept.record.solves.is_empty() && kept.record.kept.is_empty() && kept.record.files.is_empty() {
            self.forget(&kept).await
        } else {
            self.rewrite_record(&mut kept).await
        }
    }

    /// Brings back what was solved last: first the conflict, then the files, then the record goes. Each of these finds what was done already if it was cut off.
    pub(super) async fn back_to_conflict(&self, kept: Kept) -> Result<(), Failure> {
        let changed = || Failure::new(FailureKind::ChangedMeanwhile);
        let solve = kept.record.solves.last().cloned().ok_or_else(changed)?;
        let status = self.status().await?;
        let layout = self.repository.layout();
        let root = layout.root.as_deref().ok_or_else(changed)?;
        if kept.record.worktree != layout.git_dir || solve.at != place_of(&status) {
            return Err(changed());
        }
        let files: Vec<_> = solve.files.iter().map(|(file, _)| file.clone()).collect();
        let was = self.entries(Some(&solve.held), &files).await?;
        let stages = self.kept_stages(&solve.stages, &files).await?;
        let (now, index) = (self.stages(&files).await?, self.indexed(None, &files).await?);
        let of = |entries: &HashMap<RepoPath, Entry>, file: &RepoPath| entries.get(file).cloned().flatten();
        for (file, after) in &solve.files {
            let indexed = index.get(file).cloned().unwrap_or_default();
            let is_back = now.get(file) == stages.get(file);
            // A submodule passes the index on its way back.
            let was = of(&was, file).filter(|(mode, _)| *mode == SUBMODULE);
            let is_solved =
                !now.contains_key(file) && !indexed.left_out && (indexed.entry == *after || (was.is_some() && indexed.entry == was));
            if !is_back && !is_solved {
                return Err(changed());
            }
        }

        // Nothing is to be done for a file that was taken as it stood. What was typed into it since stays.
        let differ: HashMap<_, _> = solve.files.iter().filter(|(file, after)| of(&was, file) != *after).cloned().collect();
        let names: Vec<_> = differ.keys().cloned().collect();
        let space = self.space()?;
        // Ready before the last look at the disk, and a full disk ends it here.
        self.make_ready(space.path(), &names.iter().map(|file| (file.clone(), of(&was, file))).collect()).await?;
        let (disk, stays) = self.on_disk(&names).await?;
        let (mut back, mut in_the_way) = (Vec::new(), Vec::new());
        for (file, after) in &differ {
            let (was, there) = (of(&was, file), of(&disk, file));
            let is_submodule = |entry: &Entry| matches!(entry, Some((SUBMODULE, _)));
            // The folder of a submodule stays where it is, also if it was not fetched then.
            if stays.contains(file) || there == was || (is_submodule(after) && was.is_none()) {
                continue;
            }
            let is_free = match &there {
                Some(_) => there == *after && is_submodule(&there) == is_submodule(&was),
                None => was.is_none() || met(root, file).is_none(),
            };
            if is_free { back.push((file.clone(), was)) } else { in_the_way.push(file.clone()) }
        }
        if !in_the_way.is_empty() {
            in_the_way.sort();
            return Err(Failure::new(FailureKind::WouldOverwrite(in_the_way)));
        }
        self.go_on()?;
        let (submodules, back): (Vec<_>, Vec<_>) = back.into_iter().partition(|(_, was)| matches!(was, Some((SUBMODULE, _))));
        for (file, was) in submodules {
            self.put_entries(&[(file.clone(), was)].into()).await?;
            if let Err(failure) = self.bring_submodule(&file).await {
                match now.get(&file) {
                    Some(stages) => self.put_stages(&[(file, stages.clone())].into()).await?,
                    None => self.put_entries(&[(file.clone(), of(&differ, &file))].into()).await?,
                }
                return Err(failure);
            }
        }
        // The conflict comes before the marks do.
        self.put_stages(&stages).await?;
        for (file, was) in back {
            self.put_file(space.path(), root, &file, was.as_ref()).await?;
        }
        self.drop_last(kept).await
    }

    async fn kept_stages(&self, commit: &ObjectId, files: &[RepoPath]) -> Result<HashMap<RepoPath, Stages>, Failure> {
        let named: Vec<_> = files.iter().map(names_of_stages).collect::<Result<_, _>>()?;
        let entries = self.entries(Some(commit), &named.concat()).await?;
        let stages = |names: &[RepoPath; 3]| names.clone().map(|name| entries.get(&name).cloned().flatten());
        Ok(files.iter().cloned().zip(named.iter().map(stages)).collect())
    }

    /// Writes files into a folder of ours, with the line ends and filters of their names. Links and submodules are no such files.
    async fn make_ready(&self, space: &Path, files: &HashMap<RepoPath, Entry>) -> Result<(), Failure> {
        let is_file = |entry: &Entry| entry.as_ref().is_some_and(|(mode, _)| ![SUBMODULE, LINK].contains(mode));
        let files: HashMap<_, _> =
            files.iter().filter(|(_, entry)| is_file(entry)).map(|(file, entry)| (file.clone(), entry.clone())).collect();
        if files.is_empty() {
            return Ok(());
        }
        let own = self.own_index()?;
        self.put_to_write(&own, &files).await?;
        // The slash at the end makes it a folder.
        let command = own.with(self.changing("checkout-index")).glued("--prefix=", &Folder(&space.join("")));
        command.options(&["-z", "--stdin"]).input(super::listed(files.keys())).done().await?;
        Ok(())
    }

    /// Puts a file that is ready in its place, or takes it away, in one step, so that the file is the old or the new one. Only a link goes before the other comes:
    /// it is made at once, and where it led is kept.
    async fn put_file(&self, space: &Path, root: &Path, file: &RepoPath, was: Option<&(u32, ObjectId)>) -> Result<(), Failure> {
        let place = bytes::in_folder(root, file).ok_or_else(|| Failure::new(FailureKind::AccessDenied(root.to_path_buf())))?;
        let refused = |error: std::io::Error| of_system(&place, &error);
        if let Some((mode, _)) = was
            && *mode != LINK
        {
            let ready = bytes::in_folder(space, file).ok_or_else(|| Failure::new(FailureKind::AccessDenied(space.to_path_buf())))?;
            return bring(&ready, &place, true).map_err(refused);
        }
        match fs::remove_file(&place) {
            Err(error) if !matches!(error.kind(), std::io::ErrorKind::NotFound | std::io::ErrorKind::NotADirectory) => {
                return Err(refused(error));
            }
            _ => {}
        }
        let Some(link) = was else {
            without_empty_folders(root, &place);
            return Ok(());
        };
        let own = self.own_index()?;
        self.put_to_write(&own, &[(file.clone(), Some(link.clone()))].into()).await?;
        own.with(self.changing("checkout-index")).options(&["-z", "--stdin"]).input(super::listed([file])).done().await?;
        Ok(())
    }

    /// Git brings a submodule only to the commit that stands in the index, and it refuses if something in there would be lost.
    async fn bring_submodule(&self, file: &RepoPath) -> Result<(), Failure> {
        self.changing("submodule").options(&["update", "--checkout", "--no-fetch"]).path(file).done().await?;
        Ok(())
    }

    /// Puts files into conflict. A name has to go before it gets stages (git-update-index(1)); git does all of it in one step.
    async fn put_stages(&self, stages: &HashMap<RepoPath, Stages>) -> Result<(), Failure> {
        let nothing = "0".repeat(self.repository.layout().objects.digits());
        let mut lines = Vec::new();
        for (file, stages) in stages {
            lines.extend([format!("0 {nothing}\t").as_bytes(), file.as_bytes(), b"\0"].concat());
            for (number, entry) in (1..).zip(stages) {
                if let Some((mode, id)) = entry {
                    lines.extend([format!("{mode:06o} {id} {number}\t").as_bytes(), file.as_bytes(), b"\0"].concat());
                }
            }
        }
        let strictness = Strictness::of(stages.iter().flat_map(|(file, stages)| stages.iter().map(move |entry| (file, entry))))?;
        self.put_lines(strictness, lines).await
    }

    /// Writes lines for `update-index --index-info` about names that are or were in conflict into the user's index.
    async fn put_lines(&self, strictness: Strictness, lines: Vec<u8>) -> Result<(), Failure> {
        self.unlocked(|| strictness.with(self.tidy("update-index")).options(&["-z", "--index-info"]).input(lines.clone())).await?;
        self.refresh().await;
        Ok(())
    }
}

fn names_of_stages(file: &RepoPath) -> Result<[RepoPath; 3], Malformed> {
    let name =
        |stage: &[u8]| RepoPath::new([stage, b"/", file.as_bytes()].concat()).map_err(|_| Malformed("the name of a file in conflict"));
    Ok([name(b"1")?, name(b"2")?, name(b"3")?])
}

/// What waits and at which step, in one word. It is another one as soon as a commit was made, left out or given up. A stash that came back with conflicts waits for
/// nothing; there only the commit counts.
pub(super) fn place_of(status: &Status) -> String {
    let word = |id: Option<&ObjectId>| id.map_or_else(|| "-".to_owned(), ToString::to_string);
    let head = word(status.head.commit());
    let Some(operation) = &status.operation else { return format!("none/{head}") };
    let kind = match operation.kind {
        OperationKind::Merge => "merge",
        OperationKind::Squash => "squash",
        OperationKind::Rebase => "rebase",
        OperationKind::CherryPick => "cherry-pick",
        OperationKind::Revert => "revert",
        OperationKind::Bisect => "bisect",
        OperationKind::ApplyMail => "mail",
    };
    let (step, all) = operation.step.unwrap_or_default();
    format!("{kind}/{head}/{}/{}/{step}/{all}", word(operation.before.as_ref()), word(operation.other.as_ref()))
}

fn in_conflict(status: &Status, files: &[RepoPath]) -> Result<(), Failure> {
    let all = files.iter().all(|file| status.conflicts().any(|change| change.path == *file));
    if all { Ok(()) } else { Err(Failure::new(FailureKind::ChangedMeanwhile)) }
}

/// `mode SP id SP stage TAB path NUL`, the stage as its place in [`Stages`].
fn parse_stages(answer: &[u8]) -> Result<Vec<(usize, RepoPath, Entry)>, Malformed> {
    let one = |line: &[u8]| {
        let (what, path) = bytes::split_once(line, b'\t')?;
        let words: Vec<_> = what.split(|&byte| byte == b' ').collect();
        let [mode, id, stage] = words[..] else { return None };
        let stage = [b"1", b"2", b"3"].into_iter().position(|number| number == stage)?;
        Some((stage, RepoPath::new(path).ok()?, Some((bytes::mode(mode)?, bytes::id(id)?))))
    };
    answer.split(|&byte| byte == 0).filter(|line| !line.is_empty()).map(|line| one(line).ok_or(Malformed("a file in conflict"))).collect()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn stages_are_read() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let read = parse_stages(format!("100644 {id} 1\ta b\0100755 {id} 3\ta b\0").as_bytes()).unwrap();
        assert_eq!(
            read.iter().map(|(stage, _, entry)| (*stage, entry.as_ref().unwrap().0)).collect::<Vec<_>>(),
            [(0, 0o100_644), (2, 0o100_755)]
        );
        assert!(parse_stages(b"100644 x 1\ta\0").is_err());
        assert!(parse_stages(format!("100644 {id} 0\ta\0").as_bytes()).is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = parse_stages(&bytes);
        }
    }
}
