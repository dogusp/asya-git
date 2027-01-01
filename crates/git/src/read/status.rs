//! What has changed: `git status --porcelain=v2 -z` (git-status(1), "Porcelain Format Version 2").

use std::{
    fs::File,
    io::{self, BufRead as _, BufReader},
    path::PathBuf,
};

use asya_for_git_model::{
    BranchName, Change, ChangeKind, Conflict, ConflictSide, Failure, FailureKind, Head, RepoPath, Status, SubmoduleState, Tracking,
    Upstream,
};

use super::{compare::ONLY_EXACT_RENAMES, log::damaged};
use crate::{
    Repository,
    bytes::{self, Malformed},
};

/// What stands there if `HEAD` names a branch whose ref can't be read.
const UNKNOWN_BRANCH: &[u8] = b"# branch.head (unknown)";
/// A file with a NUL in its first bytes has no lines, as Git itself decides (`buffer_is_binary`).
const BINARY_LOOK: usize = 8000;

/// The state of the working tree.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StatusRead {
    /// What has changed, what is checked out, what is going on.
    pub status: Status,
    /// How many stashes there are, whoever made them.
    pub stashes: u32,
}

impl Repository {
    /// The state of the working tree. At most `limit` files are listed; files with conflicts are never left out.
    ///
    /// # Errors
    /// If git fails, as for a bare repository.
    pub async fn status(&self, limit: usize) -> Result<StatusRead, Failure> {
        let command = |renames| {
            let options = ["--porcelain=v2", "-z", "--branch", "--show-stash", "--untracked-files=all", renames, "--no-ahead-behind"];
            self.command("status").options(&options)
        };
        let answer = match command("--find-renames").done().await {
            // To find a file that was renamed and changed, contents are compared, and a partial clone may not have them.
            Err(failure) if failure.kind == FailureKind::ContentMissing => command(ONLY_EXACT_RENAMES).done().await?,
            answer => answer?,
        };
        if answer.stdout.split(|&byte| byte == 0).any(|line| line == UNKNOWN_BRANCH) {
            return Err(damaged(&answer.stderr));
        }
        let read = parse(&answer.stdout)?;
        // A branch without a commit is new or damaged. If it has one by now, somebody made it between the two questions.
        if matches!(read.head, Head::Unborn(_)) && !self.is_unborn().await? {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        let (mut changes, cut_off) = limited(read.changes, limit);
        self.count_marks(&mut changes).await?;
        let upstream = match &read.head {
            Head::Branch(branch, _) => self.upstream(branch).await?,
            Head::Unborn(_) | Head::Detached(_) => None,
        };
        let operation = self.running(&read.head).await?;
        Ok(StatusRead { status: Status { head: read.head, upstream, changes, cut_off, operation }, stashes: read.stashes })
    }

    async fn upstream(&self, branch: &BranchName) -> Result<Option<Upstream>, Failure> {
        let branches = self.branches_named(&branch.to_ref()).await?;
        Ok(branches.into_iter().find(|found| found.reference.branch().as_ref() == Some(branch)).and_then(|found| found.upstream))
    }

    /// Fills in how many conflicts still have marks.
    async fn count_marks(&self, changes: &mut [Change]) -> Result<(), Failure> {
        let Some(root) = self.layout().root.clone() else { return Ok(()) };
        let open: Vec<_> = changes.iter_mut().filter(|change| change.conflict.is_some_and(has_marks)).collect();
        if open.is_empty() {
            return Ok(());
        }
        let question = open.iter().flat_map(|change| [change.path.as_bytes(), b"\0"].concat()).collect();
        let sizes = self.command("check-attr").options(&["-z", "--stdin", "conflict-marker-size"]).input(question).done().await?;
        let sizes = parse_sizes(&sizes.stdout)?;
        let files: Vec<(Option<PathBuf>, usize)> = open
            .iter()
            .map(|change| {
                let size = sizes.iter().find(|(path, _)| *path == change.path.as_bytes()).map_or(7, |(_, size)| *size);
                (bytes::in_folder(&root, &change.path), size)
            })
            .collect();
        let marks = tokio::task::spawn_blocking(move || {
            files.into_iter().map(|(file, size)| file.and_then(|file| marks_in(&file, size).ok().flatten())).collect::<Vec<_>>()
        })
        .await
        .map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))?;
        for (change, marks) in open.into_iter().zip(marks) {
            if let Some(conflict) = &mut change.conflict {
                conflict.marks = marks;
            }
        }
        Ok(())
    }
}

/// Git writes marks only where both sides have the file.
fn has_marks(conflict: Conflict) -> bool {
    conflict.ours != ConflictSide::Deleted && conflict.theirs != ConflictSide::Deleted
}

/// None if the file has no lines or is no file.
fn marks_in(file: &std::path::Path, size: usize) -> io::Result<Option<u32>> {
    if !file.symlink_metadata()?.is_file() {
        return Ok(None);
    }
    let mut reader = BufReader::with_capacity(64 * 1024, File::open(file)?);
    if reader.fill_buf()?.iter().take(BINARY_LOOK).any(|&byte| byte == 0) {
        return Ok(None);
    }
    count(reader, size).map(Some)
}

/// How many whole conflicts there are: a start, a middle and an end, each a line of its own.
fn count(mut reader: impl io::BufRead, size: usize) -> io::Result<u32> {
    let (mut found, mut state) = (0_u32, 0);
    let mut start = Vec::new();
    let mut at_start = true;
    loop {
        let buffer = reader.fill_buf()?;
        // The last line may have no end of its own.
        let is_over = buffer.is_empty();
        if is_over && at_start {
            return Ok(found);
        }
        // A line can be longer than any memory; only its first bytes are kept.
        let end = buffer.iter().position(|&byte| byte == b'\n');
        let piece = &buffer[..end.unwrap_or(buffer.len())];
        if at_start {
            start.clear();
        }
        let room = (size + 1).saturating_sub(start.len()).min(piece.len());
        start.extend_from_slice(&piece[..room]);
        at_start = end.is_some() || is_over;
        let used = end.map_or(buffer.len(), |end| end + 1);
        reader.consume(used);
        let is = |mark: u8| {
            start.len() >= size
                && start[..size].iter().all(|&byte| byte == mark)
                && start.get(size).is_none_or(|&byte| byte == b' ' || byte == b'\r')
        };
        if !at_start {
            continue;
        }
        match state {
            _ if is(b'<') => state = 1,
            1 if is(b'=') => state = 2,
            2 if is(b'>') => {
                state = 0;
                found = found.saturating_add(1);
            }
            _ => {}
        }
    }
}

/// `path NUL conflict-marker-size NUL value NUL`
pub(super) fn parse_sizes(answer: &[u8]) -> Result<Vec<(&[u8], usize)>, Malformed> {
    // The value is a number or a word such as `unspecified`, which means 7.
    let size = |value: &[u8]| bytes::number::<usize>(value).filter(|size| (1..=1000).contains(size)).unwrap_or(7);
    Ok(bytes::records(answer, 3)?.into_iter().map(|record| (record[0], size(record[2]))).collect())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) struct Read {
    head: Head,
    stashes: u32,
    changes: Vec<Change>,
}

#[allow(clippy::many_single_char_names, reason = "they only stand for their places")]
pub(super) fn parse(answer: &[u8]) -> Result<Read, Malformed> {
    let mut records = match answer.strip_suffix(b"\0") {
        Some(answer) => answer.split(|&byte| byte == 0),
        None => return Err(Malformed("the status was cut off")),
    };
    let (mut commit, mut branch, mut stashes, mut changes) = (None, None, 0, Vec::new());
    while let Some(record) = records.next() {
        let (kind, rest) = bytes::split_once(record, b' ').ok_or(Malformed("an empty line of the status"))?;
        match kind {
            b"#" => {
                let (name, value) = bytes::split_once(rest, b' ').ok_or(Malformed("a header of the status"))?;
                match name {
                    b"branch.oid" => commit = bytes::id(value),
                    b"branch.head" => branch = Some(value),
                    b"stash" => stashes = bytes::number(value).ok_or(Malformed("the number of stashes"))?,
                    // Git may add headers.
                    _ => {}
                }
            }
            b"1" => changes.push(ordinary(&fields::<8>(rest)?, None)?),
            b"2" => {
                let [xy, sub, a, b, c, d, e, _score, path] = fields::<9>(rest)?;
                let from = records.next().ok_or(Malformed("a renamed file without its old name"))?;
                changes.push(ordinary(&[xy, sub, a, b, c, d, e, path], Some(self::path(from)?))?);
            }
            b"u" => {
                let [xy, sub, .., path] = fields::<10>(rest)?;
                changes.push(conflict(xy, sub, path)?);
            }
            b"?" => changes.push(Change {
                path: path(rest)?,
                from: None,
                kind: ChangeKind::Added,
                tracking: Tracking::Untracked,
                conflict: None,
                submodule: None,
                staged: false,
            }),
            b"!" => {}
            _ => return Err(Malformed("an unknown line of the status")),
        }
    }
    let head = match (branch, commit) {
        (Some(b"(detached)"), Some(commit)) => Head::Detached(commit),
        (Some(b"(unknown)"), None) => return Err(Malformed("the branch that is checked out is damaged")),
        (Some(name), commit) => {
            let name = BranchName::new(name).map_err(|_| Malformed("the name of the branch"))?;
            commit.map_or_else(|| Head::Unborn(name.clone()), |commit| Head::Branch(name.clone(), commit))
        }
        (None, _) => return Err(Malformed("a status without a branch")),
    };
    Ok(Read { head, stashes, changes: joined(changes) })
}

/// The fields of a line; the last one, a path, may have spaces.
fn fields<const N: usize>(rest: &[u8]) -> Result<[&[u8]; N], Malformed> {
    let fields: Vec<_> = rest.splitn(N, |&byte| byte == b' ').collect();
    fields.try_into().map_err(|_| Malformed("a line of the status has too few fields"))
}

fn path(bytes: &[u8]) -> Result<RepoPath, Malformed> {
    RepoPath::new(bytes).map_err(|_| Malformed("a path of the status"))
}

/// `XY sub mH mI mW hH hI path`
fn ordinary(fields: &[&[u8]; 8], from: Option<RepoPath>) -> Result<Change, Malformed> {
    let [xy, sub, .., name] = *fields;
    let &[index, tree] = xy else { return Err(Malformed("the letters of a changed file")) };
    let kind = match (index, tree) {
        // Taken out of the index and still there, or added again.
        (b'D', b'A') => ChangeKind::Modified,
        (b'A', _) => ChangeKind::Added,
        (b'R', _) => ChangeKind::Renamed,
        (b'C', _) => ChangeKind::Copied,
        (_, b'D') | (b'D', _) => ChangeKind::Deleted,
        // Only the wish to add it was noted (`add -N`).
        (_, b'A') => ChangeKind::Added,
        (_, b'R') => ChangeKind::Renamed,
        (_, b'C') => ChangeKind::Copied,
        (_, b'T') | (b'T', _) => ChangeKind::TypeChanged,
        (_, b'M') | (b'M', _) => ChangeKind::Modified,
        _ => return Err(Malformed("an unknown letter of a changed file")),
    };
    Ok(Change {
        path: path(name)?,
        from,
        kind,
        tracking: Tracking::Tracked,
        conflict: None,
        submodule: submodule(sub)?,
        staged: index != b'.',
    })
}

/// `N...`, or `S` and a letter or dot for each of commit, changes and new files.
fn submodule(sub: &[u8]) -> Result<Option<SubmoduleState>, Malformed> {
    match *sub {
        [b'N', ..] => Ok(None),
        [b'S', commit, changes, untracked] => {
            Ok(Some(SubmoduleState { commit: commit == b'C', changes: changes == b'M', untracked: untracked == b'U' }))
        }
        _ => Err(Malformed("the state of a submodule")),
    }
}

fn conflict(xy: &[u8], sub: &[u8], name: &[u8]) -> Result<Change, Malformed> {
    use ConflictSide::{Added, Deleted, Modified};
    let (ours, theirs) = match xy {
        b"DD" => (Deleted, Deleted),
        b"AU" => (Added, Deleted),
        b"UD" => (Modified, Deleted),
        b"UA" => (Deleted, Added),
        b"DU" => (Deleted, Modified),
        b"AA" => (Added, Added),
        b"UU" => (Modified, Modified),
        _ => return Err(Malformed("the letters of a conflict")),
    };
    Ok(Change {
        path: path(name)?,
        from: None,
        kind: ChangeKind::Conflicted,
        tracking: Tracking::Tracked,
        conflict: Some(Conflict { ours, theirs, marks: None }),
        submodule: submodule(sub)?,
        staged: false,
    })
}

/// In the order of their paths. A file that was taken out of the index but is still there stands in the answer twice, as deleted and as new; since the
/// last commit it was only changed.
fn joined(mut changes: Vec<Change>) -> Vec<Change> {
    changes.sort_by(|a, b| a.path.cmp(&b.path));
    changes.dedup_by(|second, first| {
        let twice = first.path == second.path && (first.tracking == Tracking::Untracked) != (second.tracking == Tracking::Untracked);
        if twice {
            let tracked = if first.tracking == Tracking::Tracked { &*first } else { &*second };
            let mut change = tracked.clone();
            if change.kind == ChangeKind::Deleted {
                change.kind = ChangeKind::Modified;
            }
            *first = change;
        }
        twice
    });
    changes
}

/// At most so many, and how many there were if some are left out. Conflicts stay: a merge can't go on without them.
fn limited(changes: Vec<Change>, limit: usize) -> (Vec<Change>, Option<usize>) {
    let all = changes.len();
    if all <= limit {
        return (changes, None);
    }
    let conflicts = changes.iter().filter(|change| change.conflict.is_some()).count();
    let mut room = limit.saturating_sub(conflicts);
    let kept = changes
        .into_iter()
        .filter(|change| {
            if change.conflict.is_some() {
                return true;
            }
            let fits = room > 0;
            room = room.saturating_sub(1);
            fits
        })
        .collect();
    (kept, Some(all))
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::ObjectId;
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    fn read(lines: &str) -> Result<Read, Malformed> {
        parse(format!("# branch.oid {ID}\0# branch.head main\0{}", lines.replace("ID", ID)).as_bytes())
    }

    fn change(lines: &str) -> Change {
        let mut changes = read(lines).unwrap().changes;
        assert_eq!(changes.len(), 1, "{lines}");
        changes.remove(0)
    }

    #[test]
    fn what_is_checked_out() {
        let head = |text: &str| parse(text.as_bytes()).map(|read| read.head);
        let main = BranchName::new("main").unwrap();
        let id = ObjectId::parse(ID).unwrap();
        assert_eq!(head(&format!("# branch.oid {ID}\0# branch.head main\0")), Ok(Head::Branch(main.clone(), id.clone())));
        assert_eq!(head("# branch.oid (initial)\0# branch.head main\0"), Ok(Head::Unborn(main)));
        assert_eq!(head(&format!("# branch.oid {ID}\0# branch.head (detached)\0")), Ok(Head::Detached(id)));
        assert_eq!(read("# stash 3\0# branch.new x\0").unwrap().stashes, 3);
        assert!(head("# branch.oid (initial)\0# branch.head (unknown)\0").is_err());
        assert!(head("").is_err() && head("# branch.oid (initial)\0").is_err());
    }

    #[test]
    fn letters_become_one_change_since_the_last_commit() {
        for (letters, kind, staged) in [
            (".M", ChangeKind::Modified, false),
            ("M.", ChangeKind::Modified, true),
            ("MM", ChangeKind::Modified, true),
            ("A.", ChangeKind::Added, true),
            ("AD", ChangeKind::Added, true),
            (".A", ChangeKind::Added, false),
            (".D", ChangeKind::Deleted, false),
            ("MD", ChangeKind::Deleted, true),
            ("D.", ChangeKind::Deleted, true),
            ("DA", ChangeKind::Modified, true),
            (".T", ChangeKind::TypeChanged, false),
            ("TM", ChangeKind::TypeChanged, true),
        ] {
            let change = change(&format!("1 {letters} N... 100644 100644 100644 ID ID a b\0"));
            assert_eq!((change.kind, change.staged, change.path.as_bytes()), (kind, staged, &b"a b"[..]), "{letters}");
        }
    }

    #[test]
    fn a_renamed_file_has_both_names() {
        let change = change("2 R. N... 100644 100644 100644 ID ID R100 new\nline\0old name\0");
        assert_eq!((change.kind, change.path.as_bytes()), (ChangeKind::Renamed, &b"new\nline"[..]));
        assert_eq!(change.from.unwrap().as_bytes(), b"old name");
        assert!(read("2 R. N... 100644 100644 100644 ID ID R100 new\0").is_err());
    }

    #[test]
    fn submodules_say_what_differs() {
        let change = change("1 .M SC.U 160000 160000 160000 ID ID sub\0");
        assert_eq!(change.submodule, Some(SubmoduleState { commit: true, changes: false, untracked: true }));
    }

    #[test]
    fn conflicts_say_who_did_what() {
        let change = change("u UD N... 100644 100644 000000 100644 ID ID ID un\0");
        assert_eq!(change.kind, ChangeKind::Conflicted);
        assert_eq!(change.conflict, Some(Conflict { ours: ConflictSide::Modified, theirs: ConflictSide::Deleted, marks: None }));
    }

    #[test]
    fn a_file_only_taken_out_of_the_index_is_changed() {
        let change = change("1 D. N... 100644 000000 000000 ID ID a\0? a\0");
        assert_eq!((change.kind, change.tracking, change.staged), (ChangeKind::Modified, Tracking::Tracked, true));
    }

    #[test]
    fn hostile_answers_are_refused() {
        for line in [
            "1 .M N... 100644\0",
            "1 .X N... 100644 100644 100644 ID ID a\0",
            "1 .M X 100644 100644 100644 ID ID a\0",
            "1 .M N... 100644 100644 100644 ID ID ../a\0",
            "? /etc/passwd\0",
            "u XX N... 1 1 1 1 ID ID ID a\0",
            "9 x\0",
            "? a",
            "\0",
        ] {
            assert!(read(line).is_err(), "{line:?}");
        }
    }

    #[test]
    fn the_limit_leaves_conflicts_in() {
        let lines = "? a\0? b\0? c\0u UU N... 1 1 1 1 ID ID ID z\0";
        let names = |changes: &[Change]| changes.iter().map(|change| change.path.to_string()).collect::<Vec<_>>();
        let (kept, all) = limited(read(lines).unwrap().changes, 2);
        assert_eq!((names(&kept), all), (vec!["a".to_owned(), "z".to_owned()], Some(4)));
        assert_eq!(limited(read(lines).unwrap().changes, 4).1, None);
        assert_eq!(names(&limited(read(lines).unwrap().changes, 0).0), ["z"]);
    }

    #[test]
    fn marks_are_counted() {
        let count = |text: &str| count(text.as_bytes(), 7).unwrap();
        let one = "<<<<<<< ours\na\n=======\nb\n>>>>>>> theirs\n";
        assert_eq!(count(one), 1);
        assert_eq!(count(&format!("x\n{one}y\n{one}")), 2);
        assert_eq!(count(&one.replace('\n', "\r\n")), 1);
        assert_eq!(count("<<<<<<< a\n||||||| b\n=======\n>>>>>>> c"), 1);
        assert_eq!(count("Title\n=======\n>>>>>>> quoted\n"), 0);
        assert_eq!(count("<<<<<<<< a\n=======\n>>>>>>> c\n"), 0);
        assert_eq!(count(""), 0);
    }

    #[test]
    fn marks_are_found_over_the_end_of_a_buffer() {
        let text = format!("{}\n<<<<<<< a\n=======\n>>>>>>> b\n", "x".repeat(70));
        for size in 1..90 {
            assert_eq!(count(BufReader::with_capacity(size, text.as_bytes()), 7).unwrap(), 1, "{size}");
        }
    }

    #[test]
    fn sizes_of_marks_are_read() {
        let sizes =
            parse_sizes(b"a\0conflict-marker-size\0unspecified\0b\0conflict-marker-size\x009\0c\0conflict-marker-size\x00999999999\0")
                .unwrap();
        assert_eq!(sizes, [(&b"a"[..], 7), (b"b", 9), (b"c", 7)]);
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..120), lines in "([12u?#!] [.MADRCTU]{2} (N\\.\\.\\.|S[CMU.]{3}) ([0-7]{1,6} ){0,8}[a-z ./]{0,6}\\x00){0,4}") {
            let _ = (parse(&bytes), read(&lines), parse_sizes(&bytes), count(&*bytes, 7));
        }

        #[test]
        fn every_name_comes_through(name in proptest::collection::vec(1_u8.., 1..20)) {
            prop_assume!(RepoPath::new(name.clone()).is_ok_and(|path| path.as_bytes() == name));
            let head = format!("# branch.oid {ID}\0# branch.head main\0? ");
            let line = [head.as_bytes(), &name, b"\0"].concat();
            let read = parse(&line).unwrap();
            prop_assert_eq!(read.changes[0].path.as_bytes(), &name[..]);
        }
    }
}
