//! What an [`Undo`](super::Undo) keeps, to be looked at and to be brought back file by file.
//!
//! *Can lose*: nothing. A file is written beside what is there, and never over anything.
//! *Cut off*: it is written under a name of ours and gets its own only when it is whole. Stopping, a failure or a full disk takes that one away; if the app is killed, it
//! stays behind as `.asya-for-git-…` beside the place. Some disks, such as FAT at macOS, can neither rename without writing over something nor give a file a second name. There it is
//! copied under its own name in the end, and if the app is killed during that, half of it stays under that name.

use std::{
    collections::{HashMap, HashSet},
    fs::{self, File, OpenOptions, Permissions},
    io::{self, Read as _, Seek as _},
    path::{Path, PathBuf},
};

use asya_for_git_model::{Commit, Failure, FailureKind, ObjectId, RepoPath, Revision};
use tempfile::NamedTempFile;
use tokio_util::sync::CancellationToken;

use super::{
    index::SUBMODULE,
    keep::{KeptFrom, Record, Stand},
};
use crate::{
    Content, FileChange, Repository,
    bytes::{self, Malformed},
    failure::of_system,
    run::Raw,
};

/// So many commits are told.
const COMMITS: usize = 50;
/// So many files are told.
const FILES: usize = 1000;
/// No system follows a link with a longer name.
const LINK: usize = 64 * 1024;
/// What Git LFS writes into the repository in the place of a file is shorter than this (its `docs/spec.md`).
const POINTER: usize = 1024;

/// So many bytes are copied before it is asked again whether to stop.
const PIECE: u64 = 4 << 20;

/// What is kept under one number.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct KeptWork {
    /// The commits that are on no branch and at no tag any more, here or at a remote, and that no worktree has checked out: the newest first.
    pub commits: Vec<Commit>,
    /// There are more of them.
    pub more_commits: bool,
    /// The files as they were, the newest first. One that stood there in several ways is there as often.
    pub files: Vec<KeptFile>,
    /// There are more of them.
    pub more_files: bool,
}

/// A file as it was.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct KeptFile {
    /// Its name then.
    pub path: RepoPath,
    /// What it belongs to.
    pub of: KeptFrom,
    /// What it is.
    pub kind: KeptKind,
    /// How many bytes the repository has of it; with other line ends, or with Git LFS, it has others on the disk. None for a submodule, and where the
    /// content is not here.
    pub size: Option<u64>,
    /// Its content; of a submodule, the commit.
    pub object: ObjectId,
}

/// What a kept file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum KeptKind {
    /// A file.
    File,
    /// A file that can be run.
    Executable,
    /// A link.
    Link,
    /// A commit of a submodule. There is no file to save.
    Submodule,
}

impl KeptKind {
    fn of(mode: u32) -> Self {
        match mode {
            SUBMODULE => Self::Submodule,
            0o120_000 => Self::Link,
            mode if mode & 0o100 != 0 => Self::Executable,
            _ => Self::File,
        }
    }
}

impl Repository {
    /// What is kept under the number of an [`Undo`](super::Undo), also of one that can be taken back.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if nothing is kept under it any more.
    pub async fn kept(&self, number: u64) -> Result<KeptWork, Failure> {
        let record = self.record(number).await?;
        let stands = record.stands();
        let named = record.commits().chain(stands.iter().flat_map(|stand| std::iter::once(&stand.id).chain(&stand.beside)));
        let kinds: HashMap<_, _> = self.kinds(&named.collect::<Vec<_>>()).await?.into_iter().collect();
        let mut tips: Vec<_> =
            record.commits().filter(|id| kinds.get(*id).is_some_and(|kind| matches!(kind.as_str(), "commit" | "tag"))).cloned().collect();

        let mut files = Vec::new();
        for stand in stands.iter().filter(|stand| kinds.contains_key(&stand.id)) {
            if matches!(stand.of, KeptFrom::Stashed | KeptFrom::PutAway) {
                let parents = self.parents(&stand.id).await?;
                files.extend(self.in_stash(stand, &parents).await?);
                tips.extend(parents.into_iter().next());
            } else {
                // One that is gone since can't be compared with.
                let beside: Vec<_> = stand.beside.iter().filter(|id| kinds.contains_key(*id)).collect();
                files.extend(self.only_there(&stand.id, &beside).await?.into_iter().map(|file| (stand.of, file)));
            }
        }
        let (files, more_files) = told(files)?;
        let mut commits = self.on_no_branch(&tips.iter().collect::<Vec<_>>(), COMMITS + 1).await?;
        let more_commits = commits.len() > COMMITS;
        commits.truncate(COMMITS);
        Ok(KeptWork { commits, more_commits, files: self.with_sizes(files).await?, more_files })
    }

    /// Writes a kept file to a place where nothing is, as a checkout would: with the line ends and filters of this repository, a program as one that can be run, a link
    /// as a link that leads where it led. Its content can have any size. If this future is dropped, nothing of it stays, unless it was whole and got its name in that very moment.
    /// If a filter fails nothing is saved, also where git would take the content without it.
    ///
    /// # Errors
    /// `Exists` if anything is at `to`, also a link that leads nowhere. `LargeFileMissing` if only what Git LFS keeps in its place is here. `ContentMissing` if a partial
    /// clone left it out. `ChangedMeanwhile` if nothing is kept under this number any more. A submodule, and on Windows a link, is refused with the reason in
    /// the details.
    pub async fn save_kept(&self, number: u64, file: &KeptFile, to: &Path) -> Result<(), Failure> {
        let refused = |why: String| Failure::with_details(FailureKind::Unknown, why);
        self.record(number).await?;
        let Some(folder) = to.parent().filter(|_| to.is_absolute()) else {
            return Err(refused(format!("{} is no whole name of a file.", to.display())));
        };
        // Later is later: it is looked at once more when the file gets its name.
        if to.symlink_metadata().is_ok() {
            return Err(exists(to));
        }
        match file.kind {
            KeptKind::Submodule => Err(refused(format!(
                "{} is a submodule at the commit {}. It is a repository of its own, and no file.",
                file.path, file.object
            ))),
            KeptKind::Link => match self.blob(&file.object, LINK).await? {
                Some(Content::Bytes(leads)) => link(&leads, to).map_err(|error| not_placed(to, &error)),
                Some(Content::TooLarge(_)) => Err(refused(format!("{} is a link with a name that is too long for any system.", file.path))),
                None => Err(Failure::new(FailureKind::ChangedMeanwhile)),
            },
            KeptKind::File | KeptKind::Executable => self.save_content(file, folder, to).await,
        }
    }

    async fn save_content(&self, file: &KeptFile, folder: &Path, to: &Path) -> Result<(), Failure> {
        let mut made = tempfile::Builder::new();
        made.prefix(".asya-for-git-");
        if let Some(rights) = rights(file.kind == KeptKind::Executable) {
            made.permissions(rights);
        }
        let mut made = made.tempfile_in(folder).map_err(|error| of_system(folder, &error))?;
        // Git LFS would fetch a content that is not here, without the sign-in and for as long as it takes. So it gives what it keeps in its place first, and is asked
        // for the content only if that is here.
        self.filtered(file, made.as_file_mut(), to, "1").await?;
        let pointer = pointer(made.as_file_mut()).map_err(|error| of_system(to, &error))?;
        if let Some(pointer) = pointer
            && self.has_large(&pointer).await
        {
            self.filtered(file, made.as_file_mut(), to, "0").await?;
        }
        let (name, to) = (file.path.clone(), to.to_path_buf());
        beside(move |stop| place(made, name, &to, stop)).await
    }

    /// Writes the content into this file as a checkout would, over what is in it. `skip`: whether Git LFS leaves what it keeps in the place of a file.
    async fn filtered(&self, file: &KeptFile, made: &mut File, to: &Path, skip: &'static str) -> Result<(), Failure> {
        let into = made.rewind().and_then(|()| made.set_len(0)).and_then(|()| made.try_clone()).map_err(|error| of_system(to, &error))?;
        let command = self.command("cat-file").option("--filters").glued("--path=", &Raw(file.path.as_bytes())).value(&file.object);
        // What the user does not want to be fetched is given all the same if it is here.
        let command = command.setting("lfs.fetchinclude=").setting("lfs.fetchexclude=");
        let said = command.variable("GIT_LFS_SKIP_SMUDGE", skip).answers_into(into).done().await?;
        if filter_failed(&said.stderr) { Err(self.refused(&said.stderr)) } else { Ok(()) }
    }

    /// Whether Git LFS has this content here, whole: it reaches for the server only if not (`gitfilter_smudge.go`). If it can't be asked, it can't give it either.
    async fn has_large(&self, pointer: &Pointer) -> bool {
        let Ok(said) = self.command("lfs").option("env").done().await else { return false };
        let place = Path::new(&pointer.hash[..2]).join(&pointer.hash[2..4]).join(&pointer.hash);
        stores(&said.stdout)
            .iter()
            .any(|store| store.join(&place).metadata().is_ok_and(|found| found.is_file() && found.len() == pointer.size))
    }

    async fn record(&self, number: u64) -> Result<Record, Failure> {
        let kept = self.records().await?.into_iter().find(|kept| kept.number == number);
        kept.map(|kept| kept.record).ok_or_else(|| Failure::new(FailureKind::ChangedMeanwhile))
    }

    /// The files of a tree that none of these has in the same way.
    async fn only_there(&self, tree: &ObjectId, beside: &[&ObjectId]) -> Result<Vec<FileChange>, Failure> {
        let tree = Revision::Object(tree.clone());
        let Some((first, others)) = beside.split_first() else { return self.only_in(&self.layout().objects.empty_tree(), &tree).await };
        let mut files = self.only_in(&Revision::Object((*first).clone()), &tree).await?;
        for other in others {
            let differ: HashSet<_> =
                self.only_in(&Revision::Object((*other).clone()), &tree).await?.into_iter().map(|file| file.path).collect();
            files.retain(|file| differ.contains(&file.path));
        }
        Ok(files)
    }

    /// What was brought into the list of stashes by hand can be any commit, and has only its own files. A stash has the files of the disk, its second parent what was staged, and its third, if there is one, the new files (git-stash(1)).
    async fn in_stash(&self, stand: &Stand, parents: &[ObjectId]) -> Result<Vec<(KeptFrom, FileChange)>, Failure> {
        let [before, staged, new @ ..] = parents else {
            let files = self.only_there(&stand.id, &parents.iter().collect::<Vec<_>>()).await?;
            return Ok(files.into_iter().map(|file| (stand.of, file)).collect());
        };
        let mut files = self.only_there(&stand.id, &[before]).await?;
        for new in new {
            files.extend(self.only_there(new, &[]).await?);
        }
        files.sort_by(|a, b| a.path.cmp(&b.path));
        let staged = self.only_there(staged, &[before]).await?;
        Ok(files.into_iter().map(|file| (stand.of, file)).chain(staged.into_iter().map(|file| (KeptFrom::Staged, file))).collect())
    }

    async fn with_sizes(&self, mut files: Vec<KeptFile>) -> Result<Vec<KeptFile>, Failure> {
        let contents = files.iter().filter(|file| file.kind != KeptKind::Submodule).map(|file| &file.object).collect::<Vec<_>>();
        let answer = self.sizes(&contents).await;
        let sizes = match answer {
            // A git that does not know `GIT_NO_LAZY_FETCH` ends at the first one that a partial clone left out.
            Err(failure) if failure.kind == FailureKind::ContentMissing => return Ok(files),
            sizes => sizes?,
        };
        for (file, size) in files.iter_mut().filter(|file| file.kind != KeptKind::Submodule).zip(sizes) {
            file.size = size;
        }
        Ok(files)
    }
}

/// Each content of a file once, where it came first, and whether there are more than are told.
fn told(files: Vec<(KeptFrom, FileChange)>) -> Result<(Vec<KeptFile>, bool), Malformed> {
    let (mut told, mut seen) = (Vec::new(), HashSet::new());
    for (of, file) in files {
        let (Some(object), Some(mode)) = (file.new, file.modes.1) else { return Err(Malformed("a kept file")) };
        if !seen.insert((file.path.clone(), mode, object.clone())) {
            continue;
        }
        if told.len() == FILES {
            return Ok((told, true));
        }
        told.push(KeptFile { path: file.path, of, kind: KeptKind::of(mode), size: None, object });
    }
    Ok((told, false))
}

/// Runs this on a thread for what blocks. Such a thread goes on when nobody waits any more, so it is told.
async fn beside(work: impl FnOnce(&CancellationToken) -> Result<(), Failure> + Send + 'static) -> Result<(), Failure> {
    let stop = CancellationToken::new();
    let _dropped = stop.clone().drop_guard();
    let done = tokio::task::spawn_blocking(move || work(&stop)).await;
    done.unwrap_or_else(|error| Err(Failure::with_details(FailureKind::Unknown, error.to_string())))
}

/// Git takes the content as it is if a filter fails that is not `required`, ends with 0 and only says so (`convert.c`, `sub-process.c`; in English, as every run has
/// `LC_MESSAGES=C`).
fn filter_failed(said: &[u8]) -> bool {
    let is_about = |line: &[u8], what: &[u8]| line.windows(what.len()).any(|part| part == what);
    said.split(|&byte| byte == b'\n')
        .any(|line| line.starts_with(b"error: ") && (is_about(line, b"external filter '") || is_about(line, b"subprocess '")))
}

/// The whole file gets its name, where nothing is.
fn place(mut made: NamedTempFile, name: RepoPath, to: &Path, stop: &CancellationToken) -> Result<(), Failure> {
    if pointer(made.as_file_mut()).map_err(|error| of_system(to, &error))?.is_some() {
        return Err(Failure::new(FailureKind::LargeFileMissing(name)));
    }
    made.as_file().sync_all().map_err(|error| of_system(to, &error))?;
    let stopped = || Failure::new(FailureKind::Cancelled);
    if stop.is_cancelled() {
        return Err(stopped());
    }
    let placed = match made.persist_noclobber(to) {
        Ok(_) => Ok(()),
        Err(taken) if taken.error.kind() == io::ErrorKind::AlreadyExists => Err(taken.error),
        // Not every disk can give a file another name without writing over one that is there.
        Err(other) => match copied(&mut other.file.into_file(), to, stop) {
            Err(_) if stop.is_cancelled() => return Err(stopped()),
            copied => copied,
        },
    };
    placed.map_err(|error| not_placed(to, &error))
}

/// Writes it once more, into a file that is made here. That one goes again if it does not become whole.
fn copied(from: &mut File, to: &Path, stop: &CancellationToken) -> io::Result<()> {
    let mut made = OpenOptions::new().write(true).create_new(true).open(to)?;
    let mut copy = || {
        from.rewind()?;
        while !stop.is_cancelled() {
            if io::copy(&mut from.by_ref().take(PIECE), &mut made)? == 0 {
                made.set_permissions(from.metadata()?.permissions())?;
                made.sync_all()?;
                break;
            }
        }
        if stop.is_cancelled() { Err(io::Error::other("it was stopped")) } else { Ok(()) }
    };
    let copied = copy();
    drop(made);
    if copied.is_err() {
        // What failed is told. Nothing more can be done about what is left of it.
        let _ = fs::remove_file(to);
    }
    copied
}

/// What Git LFS keeps in the repository in the place of a file.
#[derive(Debug, PartialEq, Eq)]
struct Pointer {
    /// 64 digits.
    hash: String,
    size: u64,
}

fn pointer(file: &mut File) -> io::Result<Option<Pointer>> {
    file.rewind()?;
    let mut start = Vec::new();
    file.take(POINTER as u64).read_to_end(&mut start)?;
    Ok(if start.len() < POINTER { parse_pointer(&start) } else { None })
}

/// The address of the specification comes first, and the hash and the size of the content have a line each. The second address is that of its first versions.
fn parse_pointer(text: &[u8]) -> Option<Pointer> {
    let mut lines = str::from_utf8(text).ok()?.lines();
    if !["version https://git-lfs.github.com/spec/v1", "version https://hawser.github.com/spec/v1"].contains(&lines.next()?.trim_end()) {
        return None;
    }
    let (mut hash, mut size) = (None, None);
    for line in lines {
        if let Some(found) = line.strip_prefix("oid sha256:") {
            hash = Some(found.trim_end()).filter(|hash| hash.len() == 64 && hash.bytes().all(|digit| digit.is_ascii_hexdigit()));
        } else if let Some(found) = line.strip_prefix("size ") {
            size = found.trim_end().parse().ok();
        }
    }
    Some(Pointer { hash: hash?.to_owned(), size: size? })
}

/// Where Git LFS keeps contents, from `git lfs env`: its own store, and those of the repositories this one borrows from.
fn stores(said: &[u8]) -> Vec<PathBuf> {
    let lines = said.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii_end);
    let named = lines.filter_map(|line| {
        let own = line.strip_prefix(b"LocalMediaDir=").map(|own| vec![own]);
        own.or_else(|| Some(line.strip_prefix(b"LocalReferenceDirs=")?.split(|&byte| byte == b',').map(<[u8]>::trim_ascii_start).collect()))
    });
    named.flatten().filter(|store| !store.is_empty()).filter_map(bytes::path).collect()
}

fn exists(to: &Path) -> Failure {
    Failure::new(FailureKind::Exists(to.file_name().unwrap_or(to.as_os_str()).to_string_lossy().into_owned()))
}

fn not_placed(to: &Path, error: &io::Error) -> Failure {
    if error.kind() == io::ErrorKind::AlreadyExists { exists(to) } else { of_system(to, error) }
}

/// What a new file has. The user's own mask takes away from it.
#[cfg(unix)]
#[allow(clippy::unnecessary_wraps, reason = "Windows has none")]
fn rights(is_program: bool) -> Option<Permissions> {
    use std::os::unix::fs::PermissionsExt as _;
    Some(Permissions::from_mode(if is_program { 0o777 } else { 0o666 }))
}

/// Windows has no mark for programs.
#[cfg(not(unix))]
fn rights(_is_program: bool) -> Option<Permissions> {
    None
}

/// A link never takes the place of anything, and where it leads is not looked at.
#[cfg(unix)]
fn link(leads: &[u8], to: &Path) -> io::Result<()> {
    std::os::unix::fs::symlink(bytes::path(leads).ok_or(io::ErrorKind::InvalidData)?, to)
}

/// Most users of Windows may not make links, there are two kinds of them, and one can lead to a server that is greeted with the user's name.
#[cfg(not(unix))]
fn link(leads: &[u8], _to: &Path) -> io::Result<()> {
    Err(io::Error::new(io::ErrorKind::Unsupported, format!("links are not made on Windows; this one leads to {}", bytes::text(leads))))
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::ChangeKind;
    use proptest::prelude::*;

    use super::*;

    const HASH: &str = "oid sha256:4d7a214614ab2935c943f9e0ff69d22eadbb8f32b1258daaa5e2ca24d17e2393\nsize 12345\n";

    fn change(name: &str, mode: u32, digit: char) -> (KeptFrom, FileChange) {
        let new = ObjectId::parse(&digit.to_string().repeat(40)).ok();
        let path = RepoPath::new(name).unwrap();
        let file = FileChange { path, from: None, kind: ChangeKind::Added, modes: (None, Some(mode)), old: None, new, lines: None };
        (KeptFrom::Staged, file)
    }

    #[test]
    fn each_content_is_told_once() {
        let first = (KeptFrom::GivingUp, change("a", 0o100_644, '1').1);
        let all =
            vec![first, change("a", 0o100_644, '1'), change("a", 0o100_755, '1'), change("a", 0o100_644, '2'), change("b", 0o120_000, '1')];
        let (files, more) = told(all).unwrap();
        let kinds: Vec<_> = files.iter().map(|file| (file.of, file.kind)).collect();
        assert_eq!(
            kinds,
            [
                (KeptFrom::GivingUp, KeptKind::File),
                (KeptFrom::Staged, KeptKind::Executable),
                (KeptFrom::Staged, KeptKind::File),
                (KeptFrom::Staged, KeptKind::Link)
            ]
        );
        assert!(!more);
        assert_eq!(KeptKind::of(SUBMODULE), KeptKind::Submodule);
    }

    #[test]
    fn no_more_than_the_limit_is_told() {
        let many = |count: usize| (0..count).map(|number| change(&number.to_string(), 0o100_644, '1')).collect();
        let (files, more) = told(many(FILES)).unwrap();
        assert_eq!((files.len(), more), (FILES, false));
        let (files, more) = told(many(FILES + 1)).unwrap();
        assert_eq!((files.len(), more), (FILES, true));
    }

    #[test]
    fn what_stands_for_a_large_file_is_known() {
        for address in ["https://git-lfs.github.com/spec/v1", "https://hawser.github.com/spec/v1"] {
            let known = parse_pointer(format!("version {address}\n{HASH}").as_bytes()).unwrap();
            assert_eq!((known.hash.as_str(), known.size), (&HASH[11..75], 12345));
            assert_eq!(
                parse_pointer(format!("version {address}\next-0-a sha256:12\n{HASH}").replace('\n', "\r\n").as_bytes()),
                Some(known)
            );
        }
        for text in [
            "",
            "version https://git-lfs.github.com/spec/v1\n",
            HASH,
            "version 1\n",
            "version https://git-lfs.github.com/spec/v1\noid sha256:../../../../etc/passwd\nsize 12\n",
            &format!("# version https://git-lfs.github.com/spec/v1\n{HASH}"),
        ] {
            assert_eq!(parse_pointer(text.as_bytes()), None, "{text:?}");
        }
        let mut file = tempfile::tempfile().unwrap();
        io::Write::write_all(&mut file, format!("version https://git-lfs.github.com/spec/v1\n{HASH}").as_bytes()).unwrap();
        assert!(pointer(&mut file).unwrap().is_some());
        io::Write::write_all(&mut file, &[b'\n'; POINTER]).unwrap();
        assert_eq!(pointer(&mut file).unwrap(), None, "a text about it is none");
    }

    #[test]
    fn the_stores_of_git_lfs_are_read() {
        let said =
            b"git-lfs/3.7.1\nLocalGitDir=/a/.git\nLocalMediaDir=/a b/.git/lfs/objects\nLocalReferenceDirs=/c/lfs/objects, /d/lfs/objects\n";
        assert_eq!(
            stores(said),
            ["/a b/.git/lfs/objects", "/c/lfs/objects", "/d/lfs/objects"].map(|store| bytes::path(store.as_bytes()).unwrap())
        );
        assert!(stores(b"LocalMediaDir=\nLocalReferenceDirs=\n").is_empty());
    }

    /// A disk that can't rename without writing over.
    #[test]
    fn the_second_way_writes_over_nothing_either() {
        let folder = tempfile::tempdir().unwrap();
        let (mut from, to) = (tempfile::tempfile().unwrap(), folder.path().join("a"));
        io::Write::write_all(&mut from, b"whole").unwrap();
        let stop = CancellationToken::new();
        copied(&mut from, &to, &stop).unwrap();
        assert_eq!(fs::read(&to).unwrap(), b"whole");
        fs::write(&to, "other").unwrap();
        assert_eq!(copied(&mut from, &to, &stop).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read(&to).unwrap(), b"other");
    }

    #[test]
    fn one_that_is_stopped_gets_no_name() {
        let folder = tempfile::tempdir().unwrap();
        let (to, stop) = (folder.path().join("a"), CancellationToken::new());
        let made = || {
            let mut made = NamedTempFile::new_in(folder.path()).unwrap();
            io::Write::write_all(&mut made, b"whole").unwrap();
            made
        };
        let place = || place(made(), RepoPath::new("a").unwrap(), &to, &stop);
        place().unwrap();
        fs::remove_file(&to).unwrap();
        stop.cancel();
        assert_eq!(place().unwrap_err().kind, FailureKind::Cancelled);
        assert!(copied(made().as_file_mut(), &to, &stop).is_err());
        assert_eq!(fs::read_dir(folder.path()).unwrap().count(), 0);
    }

    #[tokio::test]
    async fn the_thread_hears_that_nobody_waits_any_more() {
        let (begun, begins) = tokio::sync::oneshot::channel();
        let (tell, told) = std::sync::mpsc::channel();
        let (go, goes) = std::sync::mpsc::channel::<()>();
        let work = beside(move |stop| {
            begun.send(()).unwrap();
            goes.recv().unwrap();
            tell.send(stop.is_cancelled()).unwrap();
            Ok(())
        });
        tokio::select! {
            ended = work => unreachable!("{ended:?}"),
            begun = begins => begun.unwrap(),
        }
        go.send(()).unwrap();
        assert!(told.recv().unwrap());
    }

    #[test]
    fn a_filter_that_failed_is_heard() {
        for text in [
            "error: external filter 'false' failed 1\nerror: external filter 'false' failed\n",
            "tr: no\nerror: cannot feed the input to external filter 'tr a b'",
            "error: cannot fork to run subprocess 'x'\n",
            "error: initialization for subprocess 'x' failed",
        ] {
            assert!(filter_failed(text.as_bytes()), "{text:?}");
        }
        for text in ["", "warning: odd\n", "looking at external filter 'x'\n", "error: external"] {
            assert!(!filter_failed(text.as_bytes()), "{text:?}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = (parse_pointer(&bytes), stores(&bytes), filter_failed(&bytes));
        }
    }
}
