//! Diffs: `git diff --patch`, read by `asya-for-git-diff`.
//!
//! Which file it is and what happened to it is what the status said when the diff was asked for. The headers of a patch are used to find the part that
//! belongs to the file, and where they know of no other name while the status does.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read as _},
    path::Path,
};

use asya_for_git_diff::Limits;
use asya_for_git_model::{
    Change, ChangeKind, DiffContent, Failure, FailureKind, FileDiff, NotOnThisSystem, NotShown, ObjectId, RepoPath, Revision, Tracking,
};

use super::compare::{Compared, FileChange, PLAIN, narrowed};
use crate::{
    Repository,
    bytes::{self, Malformed},
    failure::of_system,
    read::config::ConfigKey,
    run::{Argument, End, Output},
};

/// What a patch needs so that `asya-for-git-diff` can read it. The prefixes are said since the user's configuration can take them away, and the lines
/// around a change since a patch without them could land in another place.
const PATCH: &[&str] = &["--patch", "--full-index", "--src-prefix=a/", "--dst-prefix=b/", "--unified=3", "--inter-hunk-context=0"];
/// Room for the lines before the hunks.
const HEADERS: usize = 1 << 20;
const SUBMODULE: u32 = 0o160_000;

/// The file a diff is wanted of. It is made of a [`Change`] or a [`FileChange`].
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Wanted {
    /// The file.
    pub path: RepoPath,
    /// Its name before. Without it a renamed file looks like a new one.
    pub from: Option<RepoPath>,
    /// What happened to it. The diff says the same.
    pub kind: ChangeKind,
    /// Git does not know it yet.
    pub untracked: bool,
}

impl From<&Change> for Wanted {
    fn from(change: &Change) -> Self {
        Self { path: change.path.clone(), from: change.from.clone(), kind: change.kind, untracked: change.tracking == Tracking::Untracked }
    }
}

impl From<&FileChange> for Wanted {
    fn from(change: &FileChange) -> Self {
        Self { path: change.path.clone(), from: change.from.clone(), kind: change.kind, untracked: false }
    }
}

/// How a diff is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DiffOptions {
    /// How much is shown.
    pub limits: Limits,
    /// Changes of nothing but whitespace are left out. No lines can be chosen then.
    pub hide_whitespace: bool,
}

/// The file on the disk that a diff was made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Seen {
    /// Its content.
    File {
        /// The id it would have as an object of Git, with its line ends and filters. The object itself was not written.
        stored: ObjectId,
        /// The SHA-256 of the bytes as they stand there. A filter can drop a part of them, and then `stored` does not tell that they changed.
        raw: String,
    },
    /// There was none.
    Gone,
}

/// A diff and whether a patch may be made from it. Only the engine makes one, so that whoever writes a patch can rely on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ReadDiff {
    file: FileDiff,
    whole: bool,
    seen: Option<Seen>,
}

impl ReadDiff {
    /// The diff.
    #[must_use]
    pub fn file(&self) -> &FileDiff {
        &self.file
    }

    /// The diff, without the marks.
    #[must_use]
    pub fn into_file(self) -> FileDiff {
        self.file
    }

    /// Whether some of its lines can be committed or discarded alone: it is of the working tree, no whitespace is hidden in it, it is known which
    /// content it was made of, no filter stands between Git and the disk (Git LFS is one), the file was not renamed and rewritten, and it has such lines
    /// ([`FileDiff::has_lines_to_choose`]). A patch from any other could be refused or do something nobody saw.
    #[must_use]
    pub fn lines_can_be_chosen(&self) -> bool {
        self.whole && self.seen.is_some() && self.file.has_lines_to_choose()
    }

    /// What stood on the disk when it was made. None for a diff that is not of the working tree, and where Git does not tell. Before a patch made from
    /// this diff is applied, [`Repository::is_as_seen`] has to say that this is still so.
    #[must_use]
    pub fn seen(&self) -> Option<&Seen> {
        self.seen.as_ref()
    }
}

/// One part of a patch, with the ids of the contents in it.
pub(super) struct Part {
    pub(super) diff: FileDiff,
    old: Option<ObjectId>,
    new: Option<ObjectId>,
    /// Whether the two ids were read at all.
    known: bool,
}

/// `<revision>:<path>`: a file of a commit. A revision is never an option, so neither is this.
struct FileAt<'a>(&'a Revision, &'a RepoPath);

impl Argument for FileAt<'_> {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        let mut out = self.0.to_argument()?;
        out.push(":");
        out.push(self.1.to_argument()?);
        Ok(out)
    }
}

impl Repository {
    /// The diff of one file. Two for a file that became something else, such as a link: its end and its beginning. None if nothing differs, as when
    /// only whitespace does and that is hidden.
    ///
    /// # Errors
    /// If a revision is not there or git fails.
    pub async fn diff(&self, compared: &Compared, file: &Wanted, options: &DiffOptions) -> Result<Vec<ReadDiff>, Failure> {
        let here = *compared == Compared::WorkingTree;
        let most = most(&options.limits);
        let before = if here { self.raw_on_disk(&file.path).await? } else { None };
        let mut parts = Vec::new();
        if here && file.untracked {
            parts = self.parts_of_new(&file.path, &options.limits, most).await?;
        } else {
            for revisions in self.pairs(compared).await? {
                match self.parts(&revisions, file, options, here, most).await? {
                    Some(mut found) => {
                        self.fill_modes(&mut found, &revisions, file).await?;
                        parts.extend(found);
                    }
                    None => parts.push(self.too_large(&revisions, file, here, most).await?),
                }
            }
            self.fill_sizes(&mut parts, here).await?;
        }
        let whole = here && !options.hide_whitespace && !self.is_filtered(&file.path).await?;
        // The mark is of the bytes the diff was made of only if they were the same before and after it.
        let raw = if here && self.raw_on_disk(&file.path).await? == before { Some(before) } else { None };
        let read = parts.into_iter().map(|part| {
            let seen = match (raw.clone(), part.known) {
                (Some(Some(raw)), true) => part.new.map(|stored| Seen::File { stored, raw }),
                (Some(None), true) if part.new.is_none() => Some(Seen::Gone),
                _ => None,
            };
            // A file that was renamed and then rewritten is none for `git diff`: it shows a new one, and that the old one is gone it does not show here.
            let rewritten = file.from.is_some() && part.diff.from.is_none();
            let (kind, from) = if rewritten { (part.diff.kind, None) } else { (file.kind, file.from.clone()) };
            let diff = FileDiff { path: file.path.clone(), from, kind, ..part.diff };
            ReadDiff { file: diff, whole: whole && !rewritten, seen }
        });
        Ok(read.collect())
    }

    /// Whether the file on the disk is still the one this diff was made of. `git apply` looks for the lines around a change and would find them elsewhere
    /// in a file that has changed since. False for a diff that says nothing about the disk.
    ///
    /// # Errors
    /// If the file is there and can't be read.
    pub async fn is_as_seen(&self, diff: &ReadDiff) -> Result<bool, Failure> {
        let path = &diff.file.path;
        match &diff.seen {
            None => Ok(false),
            Some(Seen::Gone) => {
                let place = self.layout().root.as_deref().and_then(|root| bytes::in_folder(root, path));
                Ok(place.is_some_and(|place| place.symlink_metadata().is_err_and(|error| error.kind() == io::ErrorKind::NotFound)))
            }
            Some(Seen::File { stored, raw }) => {
                if self.raw_on_disk(path).await?.as_ref() != Some(raw) {
                    return Ok(false);
                }
                // The attributes can have changed, and with them what Git makes of the same bytes.
                let answer = self.command("hash-object").path(path).done().await?;
                Ok(bytes::id(bytes::one_answer(&answer.stdout)).as_ref() == Some(stored))
            }
        }
    }

    /// The SHA-256 of an ordinary file as it stands on the disk. None if there is none.
    async fn raw_on_disk(&self, path: &RepoPath) -> Result<Option<String>, Failure> {
        let Some(place) = self.layout().root.as_deref().and_then(|root| bytes::in_folder(root, path)) else { return Ok(None) };
        let named = place.clone();
        let read = tokio::task::spawn_blocking(move || {
            if !place.symlink_metadata()?.is_file() {
                return Ok(None);
            }
            bytes::hash_of_file(&place).map(Some)
        });
        match read.await.unwrap_or_else(|error| Err(io::Error::other(error))) {
            Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => Ok(None),
            Err(error) => Err(of_system(&named, &error)),
            Ok(raw) => Ok(raw),
        }
    }

    /// Those of these files that Git LFS keeps when they are committed: an attribute gives them to it, and it is set up here. Without that Git would keep them whole.
    ///
    /// # Errors
    /// If git can't read the attributes or the configuration.
    pub async fn kept_in_lfs(&self, files: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        // Git takes `process` first, and `clean` without it (gitattributes(5), "filter").
        let mut is_set_up = false;
        for key in ["filter.lfs.process", "filter.lfs.clean"] {
            let Ok(key) = ConfigKey::new(key) else { continue };
            is_set_up |= self.setting(&key).await?.is_some_and(|setting| !setting.value.is_empty());
        }
        if !is_set_up {
            return Ok(Vec::new());
        }
        self.given_to_lfs(files).await
    }

    /// Those of these files that an attribute gives to Git LFS, whether or not it is set up here. This starts no filter.
    pub(crate) async fn given_to_lfs(&self, files: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
        if files.is_empty() {
            return Ok(Vec::new());
        }
        let question = files.iter().flat_map(|path| [path.as_bytes(), b"\0"]).collect::<Vec<_>>().concat();
        let answer = self.command("check-attr").options(&["-z", "--stdin", "filter"]).input(question).done().await?;
        let records = bytes::records(&answer.stdout, 3)?;
        if records.len() != files.len() {
            return Err(Malformed("the attributes of files").into());
        }
        Ok(files.iter().zip(records).filter(|(_, record)| record[2] == b"lfs").map(|(path, _)| path.clone()).collect())
    }

    /// Whether a filter turns the file into something else before Git keeps it (gitattributes(5), "filter").
    async fn is_filtered(&self, path: &RepoPath) -> Result<bool, Failure> {
        let question = [path.as_bytes(), b"\0"].concat();
        let answer = self.command("check-attr").options(&["-z", "--stdin", "filter"]).input(question).done().await?;
        Ok(parse_filtered(&answer.stdout)?)
    }

    /// The parts of a patch that belong to the file; none if the patch is longer than `most`.
    pub(super) async fn parts(
        &self,
        revisions: &[Revision],
        file: &Wanted,
        options: &DiffOptions,
        here: bool,
        most: usize,
    ) -> Result<Option<Vec<Part>>, Failure> {
        let patch = || {
            let command = self.command("diff").options(PLAIN).options(PATCH);
            let command = if options.hide_whitespace { command.option("--ignore-all-space") } else { command };
            command.end_of_options().limit(most)
        };
        let Some(answer) = self.answered(narrowed(patch(), revisions, Some(file)).run().await?, &[0])? else { return Ok(None) };
        let mut parts = read(&answer, &options.limits)?;
        // With both names of a renamed file asked for, a new file under the old name comes too.
        parts.retain(|part| part.diff.path == file.path);
        let gone = |part: &Part| part.diff.kind == ChangeKind::Deleted;
        // A file that was taken out of the index but is still on the disk counts as deleted for `git diff`. The status knows better, and the
        // file itself can be compared.
        if here
            && file.kind != ChangeKind::Deleted
            && !parts.is_empty()
            && parts.iter().all(gone)
            && let [revision] = revisions
        {
            let command = patch().value(&FileAt(revision, &file.path)).path(&file.path);
            let Some(answer) = self.answered(command.run().await?, &[0])? else { return Ok(None) };
            return read(&answer, &options.limits).map(Some);
        }
        Ok(Some(parts))
    }

    /// The bytes of a run that may be longer than wanted.
    fn answered(&self, answer: Output, good: &[i32]) -> Result<Option<Vec<u8>>, Failure> {
        if answer.end == End::Full {
            return Ok(None);
        }
        if answer.code.is_some_and(|code| good.contains(&code)) {
            return Ok(Some(answer.stdout));
        }
        Err(self.refused(&answer.stderr))
    }

    /// So many bytes were read of the patch before it was stopped; there are more.
    async fn too_large(&self, revisions: &[Revision], file: &Wanted, here: bool, read: usize) -> Result<Part, Failure> {
        let found = self.changed(revisions, Some(file)).await?.into_iter().find(|found| found.path == file.path);
        let bytes = u64::try_from(read).unwrap_or(u64::MAX);
        let mut modes = found.map_or((None, None), |found| found.modes);
        // It was only taken out of the index.
        if here && file.kind != ChangeKind::Deleted && modes.1.is_none() {
            let place = self.layout().root.as_deref().and_then(|root| bytes::in_folder(root, &file.path));
            modes.1 = place.and_then(|place| place.symlink_metadata().ok()).map(|found| bytes::mode_on_disk(&found));
        }
        let mut part = Part::unknown(&file.path, file.kind, modes, DiffContent::NotShown(NotShown::TooLarge(bytes)));
        part.diff.from.clone_from(&file.from);
        Ok(part)
    }

    /// Of a file with nothing but another name Git writes no mode into the patch.
    async fn fill_modes(&self, parts: &mut [Part], revisions: &[Revision], file: &Wanted) -> Result<(), Failure> {
        if parts.iter().all(|part| part.diff.modes != (None, None)) {
            return Ok(());
        }
        let Some(found) = self.changed(revisions, Some(file)).await?.into_iter().find(|found| found.path == file.path) else {
            return Ok(());
        };
        for part in parts.iter_mut().filter(|part| part.diff.modes == (None, None)) {
            part.diff.modes = found.modes;
        }
        Ok(())
    }

    /// "Binary files differ" has no sizes.
    async fn fill_sizes(&self, parts: &mut [Part], here: bool) -> Result<(), Failure> {
        for part in parts {
            let DiffContent::Binary { old, new } = &mut part.diff.content else { continue };
            // What stands in the working tree is no object yet.
            let ids: Vec<_> = part.old.iter().chain(part.new.iter().filter(|_| !here)).collect();
            let mut sizes = self.sizes(&ids).await?.into_iter();
            *old = part.old.as_ref().and_then(|_| sizes.next().flatten());
            *new = match &part.new {
                Some(_) if here => self.size_on_disk(&part.diff.path).await,
                Some(_) => sizes.next().flatten(),
                None => None,
            };
        }
        Ok(())
    }

    /// Everything in a file that Git does not know is new. `git diff --no-index` shows it without a trace in the index.
    async fn parts_of_new(&self, path: &RepoPath, limits: &Limits, most: usize) -> Result<Vec<Part>, Failure> {
        let Some(place) = self.layout().root.as_deref().and_then(|root| bytes::in_folder(root, path)) else { return Ok(Vec::new()) };
        // It is gone since the status was read.
        let Ok(found) = place.symlink_metadata() else { return Ok(Vec::new()) };
        let new = |mode, content| Part::unknown(path, ChangeKind::Added, (None, mode), content);
        if found.is_dir() {
            // Git lists a folder only if it is a repository of its own, which can't be committed as files.
            return Ok(vec![new(Some(SUBMODULE), DiffContent::Submodule { old: None, new: None })]);
        }
        let command = self.command("diff").options(PLAIN).options(PATCH).option("--no-index").fixed_path("/dev/null");
        // `-` alone would mean the input.
        let dash = path.as_bytes() == b"-";
        let command = if dash { command.fixed_path("./-") } else { command.path(path) };
        // 1: they differ.
        let Some(mut answer) = self.answered(command.limit(most).run().await?, &[0, 1])? else {
            return Ok(vec![new(Some(bytes::mode_on_disk(&found)), DiffContent::NotShown(NotShown::TooLarge(found.len())))]);
        };
        if dash {
            answer = without_dot(&answer);
        }
        let mut parts = read(&answer, limits)?;
        if parts.is_empty() {
            // Git says with 1 too that it could not read the file.
            return match readable(&place) {
                Ok(()) => Ok(vec![new(Some(bytes::mode_on_disk(&found)), DiffContent::Same)]),
                Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Vec::new()),
                Err(error) => Err(of_system(&place, &error)),
            };
        }
        for part in &mut parts {
            if let DiffContent::Binary { new, .. } = &mut part.diff.content {
                *new = Some(found.len());
            }
        }
        Ok(parts)
    }
}

impl Part {
    fn unknown(path: &RepoPath, kind: ChangeKind, modes: (Option<u32>, Option<u32>), content: DiffContent) -> Self {
        Self { diff: FileDiff { path: path.clone(), from: None, kind, modes, content }, old: None, new: None, known: false }
    }
}

/// `path NUL filter NUL value NUL`. A value of `unspecified` or `unset` means none.
fn parse_filtered(answer: &[u8]) -> Result<bool, Malformed> {
    let records = bytes::records(answer, 3)?;
    let [record] = &records[..] else { return Err(Malformed("the attributes of a file")) };
    Ok(record[2] != b"unspecified" && record[2] != b"unset")
}

fn readable(place: &Path) -> io::Result<()> {
    File::open(place)?.read(&mut [0]).map(|_| ())
}

/// `./-` in the headers as `-`.
fn without_dot(answer: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(answer.len());
    let mut in_headers = true;
    for line in answer.split_inclusive(|&byte| byte == b'\n') {
        in_headers &= !line.starts_with(b"@@ ");
        let mut rest = line;
        while in_headers && let Some(at) = rest.windows(4).position(|piece| piece == b"/./-") {
            out.extend_from_slice(&rest[..at]);
            out.extend_from_slice(b"/-");
            rest = &rest[at + 4..];
        }
        out.extend_from_slice(rest);
    }
    out
}

fn most(limits: &Limits) -> usize {
    usize::try_from(limits.bytes_max).unwrap_or(usize::MAX).saturating_add(HEADERS)
}

fn read(answer: &[u8], limits: &Limits) -> Result<Vec<Part>, Failure> {
    let diffs = asya_for_git_diff::parse(answer, limits)
        .map_err(|error| Failure::with_details(FailureKind::Unknown, format!("The diff can't be read: {error}")))?;
    let mut ids = parse_ids(answer);
    // A note about a conflict stands between the parts and is no part of its own.
    if ids.len() != diffs.len() {
        ids = vec![None; diffs.len()];
    }
    let parts = diffs.into_iter().zip(ids).map(|(diff, ids)| {
        let known = ids.is_some();
        let (old, new) = ids.unwrap_or_default();
        Part { diff, old, new, known }
    });
    Ok(parts.collect())
}

type Ids = (Option<ObjectId>, Option<ObjectId>);

/// The ids in the `index` line of each part; none for a part without that line, or with those of several parents. Every line of a hunk has a sign or a
/// space before it, so these words at the start of a line are always a header.
fn parse_ids(answer: &[u8]) -> Vec<Option<Ids>> {
    let mut found = Vec::new();
    for line in answer.split(|&byte| byte == b'\n') {
        if line.starts_with(b"diff --") {
            found.push(None);
        } else if let Some(rest) = line.strip_prefix(b"index ")
            && let Some(last) = found.last_mut()
        {
            *last = pair(rest);
        }
    }
    found
}

/// `id..id`, with the mode behind it if both sides have the same.
fn pair(text: &[u8]) -> Option<Ids> {
    let ids = bytes::split_once(text, b' ').map_or(text, |(ids, _)| ids);
    let at = ids.windows(2).position(|two| two == b"..")?;
    let whole = |id: &[u8]| ObjectId::parse(std::str::from_utf8(id).ok()?).ok();
    let (old, new) = (whole(&ids[..at])?, whole(&ids[at + 2..])?);
    Some((Some(old).filter(|id| !id.is_zero()), Some(new).filter(|id| !id.is_zero())))
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::Hunk;
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    fn id() -> ObjectId {
        ObjectId::parse(ID).unwrap()
    }

    #[test]
    fn lines_are_chosen_only_where_a_patch_is_right() {
        let make = |kind, mode, whole, seen| {
            let hunks = vec![Hunk { old: (1, 1), new: (1, 1), heading: Vec::new(), lines: Vec::new() }];
            let content = DiffContent::Text { hunks, long_lines: false };
            let file = FileDiff { path: RepoPath::new("a").unwrap(), from: None, kind, modes: (Some(mode), Some(mode)), content };
            ReadDiff { file, whole, seen }.lines_can_be_chosen()
        };
        let seen = || Some(Seen::File { stored: id(), raw: String::new() });
        assert!(make(ChangeKind::Modified, 0o100_644, true, seen()));
        assert!(make(ChangeKind::Deleted, 0o100_644, true, Some(Seen::Gone)));
        assert!(!make(ChangeKind::Modified, 0o100_644, false, seen()));
        assert!(!make(ChangeKind::Modified, 0o100_644, true, None));
        assert!(!make(ChangeKind::Conflicted, 0o100_644, true, seen()));
        assert!(!make(ChangeKind::Modified, 0o120_000, true, seen()));
    }

    #[test]
    fn ids_stand_with_their_parts() {
        let zero = "0".repeat(40);
        let answer = format!(
            "diff --git a/a b/a\nindex {ID}..{zero} 100644\n--- a/a\n+++ b/a\n@@ -1 +1 @@\n-index {ID}..{ID}\n+diff --git x\n\
             diff --git a/b b/b\nold mode 100644\nnew mode 100755\ndiff --cc c\nindex {ID},{ID}..{ID}\n"
        );
        assert_eq!(parse_ids(answer.as_bytes()), [Some((Some(id()), None)), None, None]);
    }

    #[test]
    fn filters_are_known_by_their_attribute() {
        let read = |value: &str| parse_filtered(format!("a\0filter\0{value}\0").as_bytes());
        assert_eq!((read("lfs"), read("set")), (Ok(true), Ok(true)));
        assert_eq!((read("unspecified"), read("unset")), (Ok(false), Ok(false)));
        assert!(parse_filtered(b"").is_err() && parse_filtered(b"a\0filter\0").is_err());
    }

    #[test]
    fn a_file_named_like_the_input_gets_its_name_back() {
        let answer = b"diff --git a/./- b/./-\n--- /dev/null\n+++ b/./-\n@@ -0,0 +1 @@\n+a/./-\n";
        assert_eq!(without_dot(answer), b"diff --git a/- b/-\n--- /dev/null\n+++ b/-\n@@ -0,0 +1 @@\n+a/./-\n");
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(any::<u8>(), 0..80), text in "((diff --git a b|index [0-9a-f]{0,3}\\.\\.|@@ |a/\\./-| )\n?){0,8}") {
            for answer in [&bytes[..], text.as_bytes()] {
                let _ = (parse_ids(answer), without_dot(answer), parse_filtered(answer));
                let _ = read(answer, &Limits::default());
            }
        }
    }
}
