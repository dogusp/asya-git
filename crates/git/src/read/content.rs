//! Whole contents: `git cat-file --batch` (git-cat-file(1), "BATCH OUTPUT"), and the files themselves.

use std::{
    ffi::OsString,
    fs::File,
    io::{self, Read as _},
    path::{Path, PathBuf},
};

use asya_for_git_diff::Limits;
use asya_for_git_model::{
    ChangeKind, DiffContent, EndOfLine, Failure, FailureKind, Hunk, LineKind, NotOnThisSystem, ObjectId, RepoPath, Revision,
};

use super::{
    compare::Compared,
    diff::{DiffOptions, Wanted},
};
use crate::{
    Repository,
    bytes::{self, Malformed},
    run::{Argument, End},
};

/// Room for the line before the content, which says the whole name again if there is no such object.
const HEADER_MAX: usize = 64 * 1024;

/// Where a file is taken from.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Source {
    /// The disk: its bytes as they are there, before Git changes line ends or filters them.
    WorkingTree,
    /// The index.
    Index,
    /// A commit or a tree.
    At(Revision),
}

/// The content of a file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Content {
    /// All of it.
    Bytes(Vec<u8>),
    /// It has more bytes than wanted: so many.
    TooLarge(u64),
}

/// `<revision>:<path>`, `:0:<path>` or an id. All of them come from checked parts, so none looks like an option.
struct Name<'a>(&'a [u8]);

impl Argument for Name<'_> {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        bytes::path(self.0).map(PathBuf::into_os_string).ok_or(NotOnThisSystem)
    }
}

impl Repository {
    /// A whole file; of a link, where it leads. None if there is no file of this name, or if it is a submodule.
    ///
    /// # Errors
    /// If there is no such revision or the file can't be read, and if a partial clone left its content out
    /// ([`content_is_missing`](crate::content_is_missing)).
    pub async fn file(&self, source: &Source, path: &RepoPath, limit: usize) -> Result<Option<Content>, Failure> {
        let before = match source {
            Source::WorkingTree => return self.file_on_disk(path, limit).await,
            Source::Index => b":0:".to_vec(),
            Source::At(revision) => {
                let name = revision.argument().map_err(|wrong| Failure::with_details(FailureKind::Unknown, wrong.to_string()))?;
                [bytes::of(&name), b":"].concat()
            }
        };
        self.object([&before[..], path.as_bytes()].concat(), limit).await
    }

    /// The new side of a comparison as Git compared it, for the lines between the hunks of a diff ([`asya_for_git_diff::WholeFile`]). In the
    /// working tree that is not the file on the disk, whose line ends may be others. None if there is no such side.
    ///
    /// # Errors
    /// If git fails.
    pub async fn new_side(&self, compared: &Compared, file: &Wanted, limit: usize) -> Result<Option<Content>, Failure> {
        let at = match compared {
            Compared::WorkingTree => return self.new_side_on_disk(file, limit).await,
            Compared::Commit(id) => Revision::Object(id.clone()),
            Compared::Between(_, second) | Compared::SinceParted(_, second) => second.clone(),
            Compared::Stash(id) => {
                let changed = self.file(&Source::At(Revision::Object(id.clone())), &file.path, limit).await?;
                if changed.is_some() || self.parents(id).await?.len() != 3 {
                    return Ok(changed);
                }
                Revision::Parent(id.clone(), 3)
            }
        };
        self.file(&Source::At(at), &file.path, limit).await
    }

    /// The bytes of a blob, for a picture. None if there is no such blob.
    ///
    /// # Errors
    /// If git fails.
    pub async fn blob(&self, id: &ObjectId, limit: usize) -> Result<Option<Content>, Failure> {
        self.object(id.as_str().into(), limit).await
    }

    /// How many bytes each of these objects has; none for one that is not there.
    pub(super) async fn sizes(&self, ids: &[&ObjectId]) -> Result<Vec<Option<u64>>, Failure> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let question = ids.iter().flat_map(|id| [id.as_str().as_bytes(), b"\0"].concat()).collect();
        let answer = self.command("cat-file").options(&["--batch-check", "-z"]).input(question).done().await?;
        let sizes: Vec<_> =
            answer.stdout.split_inclusive(|&byte| byte == b'\n').map(|line| header(line).map(|(_, size, _)| size)).collect();
        if sizes.len() == ids.len() { Ok(sizes) } else { Err(Malformed("the sizes of objects").into()) }
    }

    /// `name` is whatever Git takes for an object. It stands in the input, so it can't be an option, and ends with a NUL, so it can have line breaks.
    async fn object(&self, mut name: Vec<u8>, limit: usize) -> Result<Option<Content>, Failure> {
        let named = name.clone();
        name.push(0);
        let limit_all = limit.saturating_add(HEADER_MAX);
        let answer = self.command("cat-file").options(&["--batch", "-z"]).input(name).limit(limit_all).run().await?;
        if answer.end != End::Full && answer.code != Some(0) {
            return Err(self.refused(&answer.stderr));
        }
        let found = parse(&answer.stdout, limit)?;
        // For `cat-file` a content that a partial clone left out is missing like a file that never was. The name of the object is known then.
        if found.is_none() && self.layout().partial && answer.stdout.ends_with(b" missing\n") {
            let known = self.command("rev-parse").options(&["--verify", "--quiet"]).end_of_options().value(&Name(&named)).run().await?;
            if known.code == Some(0) {
                let id = bytes::text(bytes::one_answer(&known.stdout));
                return Err(self.refused(format!("fatal: could not fetch {id} from promisor remote").as_bytes()));
            }
        }
        Ok(found)
    }

    async fn file_on_disk(&self, path: &RepoPath, limit: usize) -> Result<Option<Content>, Failure> {
        let Some(place) = self.layout().root.as_deref().and_then(|root| bytes::in_folder(root, path)) else { return Ok(None) };
        let named = place.clone();
        let read = tokio::task::spawn_blocking(move || read(&place, limit)).await.unwrap_or_else(|error| Err(io::Error::other(error)));
        read.map_err(|error| not_read(&named, &error))
    }

    /// What Git made of the file on the disk: the old side with the changes of the diff.
    async fn new_side_on_disk(&self, file: &Wanted, limit: usize) -> Result<Option<Content>, Failure> {
        if file.untracked {
            return self.file_on_disk(&file.path, limit).await;
        }
        let limits = Limits { bytes_large: u64::MAX, bytes_max: u64::MAX, lines_max: usize::MAX, line_max: usize::MAX };
        let options = DiffOptions { limits, hide_whitespace: false };
        // Both sides of the file can stand in the patch, and a sign before each line.
        let most = limit.saturating_mul(4).saturating_add(1 << 20);
        for revisions in self.pairs(&Compared::WorkingTree).await? {
            let Some(parts) = self.parts(&revisions, file, &options, true, most).await? else {
                let size = self.size_on_disk(&file.path).await.unwrap_or(0);
                return Ok(Some(Content::TooLarge(size)));
            };
            let Some(revision) = revisions.into_iter().next() else { continue };
            // Of a file that became something else, the second part is what it is now.
            let changes: &[Hunk] = match parts.last().map(|part| &part.diff) {
                None => &[],
                Some(diff) if diff.kind == ChangeKind::Deleted => return Ok(None),
                Some(diff) => match &diff.content {
                    DiffContent::Same => &[],
                    DiffContent::Text { hunks, .. } => hunks,
                    _ => return self.file_on_disk(&file.path, limit).await,
                },
            };
            let source = Source::At(revision);
            let old = match self.file(&source, file.from.as_ref().unwrap_or(&file.path), most).await? {
                Some(Content::Bytes(old)) if parts.len() < 2 => old,
                Some(Content::TooLarge(size)) => return Ok(Some(Content::TooLarge(size))),
                Some(Content::Bytes(_)) | None => Vec::new(),
            };
            let new = with_changes(&old, changes).ok_or(Malformed("a diff that does not fit its file"))?;
            let size = u64::try_from(new.len()).unwrap_or(u64::MAX);
            return Ok(Some(if new.len() > limit { Content::TooLarge(size) } else { Content::Bytes(new) }));
        }
        Ok(None)
    }

    pub(super) async fn size_on_disk(&self, path: &RepoPath) -> Option<u64> {
        let place = bytes::in_folder(self.layout().root.as_deref()?, path)?;
        tokio::task::spawn_blocking(move || place.symlink_metadata().ok().map(|found| found.len())).await.ok().flatten()
    }
}

/// The old file with the hunks of a diff in it. None if they don't fit.
fn with_changes(old: &[u8], hunks: &[Hunk]) -> Option<Vec<u8>> {
    let mut lines = old.split_inclusive(|&byte| byte == b'\n');
    let mut new = Vec::with_capacity(old.len());
    let mut done = 0;
    for hunk in hunks {
        let (first, count) = (usize::try_from(hunk.old.0).ok()?, usize::try_from(hunk.old.1).ok()?);
        // With nothing of the old file in it, a hunk names the line it stands behind.
        let before = if count == 0 { first } else { first.checked_sub(1)? };
        for _ in 0..before.checked_sub(done)? {
            new.extend_from_slice(lines.next()?);
        }
        for _ in 0..count {
            lines.next()?;
        }
        done = before + count;
        for line in hunk.lines.iter().filter(|line| line.kind != LineKind::Deleted) {
            new.extend_from_slice(&line.bytes);
            new.extend_from_slice(match line.end {
                EndOfLine::Lf => b"\n",
                EndOfLine::CrLf => b"\r\n",
                EndOfLine::None => b"",
            });
        }
    }
    lines.for_each(|line| new.extend_from_slice(line));
    Some(new)
}

fn not_read(place: &Path, error: &io::Error) -> Failure {
    let kind =
        if error.kind() == io::ErrorKind::PermissionDenied { FailureKind::AccessDenied(place.to_path_buf()) } else { FailureKind::Unknown };
    Failure::with_details(kind, format!("{}: {error}", place.display()))
}

fn read(place: &Path, limit: usize) -> io::Result<Option<Content>> {
    let found = match place.symlink_metadata() {
        Ok(found) => found,
        Err(error) if matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory) => return Ok(None),
        Err(error) => return Err(error),
    };
    if found.is_symlink() {
        return Ok(Some(Content::Bytes(place.read_link()?.into_os_string().into_encoded_bytes())));
    }
    if !found.is_file() {
        return Ok(None);
    }
    // It may grow while it is read.
    let most = u64::try_from(limit).unwrap_or(u64::MAX);
    let mut content = Vec::new();
    File::open(place)?.take(most.saturating_add(1)).read_to_end(&mut content)?;
    Ok(Some(if content.len() > limit { Content::TooLarge(found.len().max(most.saturating_add(1))) } else { Content::Bytes(content) }))
}

/// `id type size LF`, and what follows. None for an object that is not there, whose name is only said again.
fn header(answer: &[u8]) -> Option<(&[u8], u64, &[u8])> {
    let (line, rest) = bytes::split_once(answer, b'\n')?;
    let mut words = line.split(|&byte| byte == b' ');
    let (id, kind, size) = (words.next()?, words.next()?, words.next()?);
    bytes::id(id)?;
    if words.next().is_some() { None } else { Some((kind, bytes::number(size)?, rest)) }
}

fn parse(answer: &[u8], limit: usize) -> Result<Option<Content>, Malformed> {
    let Some((kind, size, content)) = header(answer) else {
        let nothing = [&b" missing\n"[..], b" submodule\n", b" ambiguous\n"].iter().any(|end| answer.ends_with(end));
        return if nothing { Ok(None) } else { Err(Malformed("the answer about an object")) };
    };
    if kind != b"blob" {
        return Ok(None);
    }
    match usize::try_from(size) {
        Ok(size) if size <= limit => {
            let content = content.strip_suffix(b"\n").filter(|content| content.len() == size).ok_or(Malformed("an object was cut off"))?;
            Ok(Some(Content::Bytes(content.to_vec())))
        }
        _ => Ok(Some(Content::TooLarge(size))),
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{DiffLine, LineNumbers};
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    fn answer(text: &str) -> Result<Option<Content>, Malformed> {
        parse(text.replace("ID", ID).as_bytes(), 4)
    }

    #[test]
    fn objects_are_read() {
        assert_eq!(answer("ID blob 3\na\nb\n"), Ok(Some(Content::Bytes(b"a\nb".to_vec()))));
        assert_eq!(answer("ID blob 0\n\n"), Ok(Some(Content::Bytes(vec![]))));
        assert_eq!(answer("ID blob 500\nabcd"), Ok(Some(Content::TooLarge(500))));
        assert_eq!(answer("ID tree 3\nabc\n"), Ok(None));
        assert_eq!(answer("HEAD:a\nb missing\n"), Ok(None));
        assert_eq!(answer("ID submodule\n"), Ok(None));
    }

    #[test]
    fn half_an_object_is_refused() {
        for text in ["", "ID blob 3\nab", "ID blob 3\nab\n", "ID blob x\nabc\n", "ID blob"] {
            assert!(answer(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn changes_are_put_into_the_old_file() {
        let hunk = |old, lines: &[(LineKind, &str)]| Hunk {
            old,
            new: (0, 0),
            heading: Vec::new(),
            lines: lines
                .iter()
                .map(|(kind, text)| DiffLine {
                    kind: *kind,
                    numbers: LineNumbers { old: None, new: None },
                    bytes: text.as_bytes().to_vec(),
                    end: EndOfLine::Lf,
                })
                .collect(),
        };
        let old = b"1\n2\n3\n4";
        assert_eq!(with_changes(old, &[]).unwrap(), old);
        let changed = [hunk((1, 0), &[(LineKind::Added, "new")]), hunk((3, 1), &[(LineKind::Deleted, "3"), (LineKind::Added, "three")])];
        assert_eq!(with_changes(old, &changed).unwrap(), b"1\nnew\n2\nthree\n4");
        assert_eq!(with_changes(b"", &[hunk((0, 0), &[(LineKind::Added, "a")])]).unwrap(), b"a\n");
        assert_eq!(with_changes(b"1\n", &[hunk((5, 1), &[])]), None);
        assert_eq!(with_changes(b"1\n", &[hunk((1, 1), &[]), hunk((1, 1), &[])]), None);
        assert_eq!(with_changes(b"1\n", &[hunk((0, 1), &[])]), None);
    }

    #[test]
    fn files_are_read_up_to_a_limit() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        assert_eq!(read(&file, 4).unwrap(), None);
        std::fs::write(&file, "abcd").unwrap();
        assert_eq!(read(&file, 4).unwrap(), Some(Content::Bytes(b"abcd".to_vec())));
        assert_eq!(read(&file, 3).unwrap(), Some(Content::TooLarge(4)));
        assert_eq!(read(folder.path(), 3).unwrap(), None);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_is_not_followed() {
        let folder = tempfile::tempdir().unwrap();
        let link = folder.path().join("link");
        std::os::unix::fs::symlink("/etc/passwd", &link).unwrap();
        assert_eq!(read(&link, 4).unwrap(), Some(Content::Bytes(b"/etc/passwd".to_vec())));
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..60), size in 0_u64.., content in proptest::collection::vec(any::<u8>(), 0..9)) {
            let _ = parse(&bytes, 4);
            let _ = parse(&[format!("{ID} blob {size}\n").as_bytes(), &content].concat(), 4);
            let whole = [format!("{ID} blob {}\n", content.len()).as_bytes(), &content, b"\n"].concat();
            prop_assert_eq!(parse(&whole, 9), Ok(Some(Content::Bytes(content))));
        }
    }
}
