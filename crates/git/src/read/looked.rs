//! How files stand on the disk at one moment, without their content: enough to tell later whether somebody has written one since.

use std::{
    collections::BTreeMap,
    fmt,
    fs::{self, FileType, Permissions},
    path::{Path, PathBuf},
    time::SystemTime,
};

use asya_for_git_model::{Failure, FailureKind, ObjectId, RepoPath};

use crate::{Repository, bytes, run::NO_FOUND_BARE};

/// What [`Repository::look_at`] found. Two are the same if none of the files was written in between.
///
/// A file is known by its kind, its rights, its size and the time of its last change. One that was written with as many bytes within the same tick of the disk's clock
/// (2 seconds on FAT, much less elsewhere), or whose time was set back, looks the same. The repository of a submodule, or any other among the files, is known by what it has checked
/// out, the log of that and the commit it stands at, as only its commit counts here. Of a submodule that was not fetched and of a file that a sparse checkout left out the disk says nothing:
/// they are known by what the index has.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct Looked(BTreeMap<RepoPath, Look>);

#[derive(Clone, PartialEq, Eq)]
struct Look {
    stamps: Vec<Option<Stamp>>,
    /// Of a repository. None also if git does not say it.
    commit: Option<ObjectId>,
    /// Mode and object in the index, for what is taken from there alone.
    indexed: Option<(u32, ObjectId)>,
}

/// Names are content of the repository and don't belong into a log.
impl fmt::Debug for Looked {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Looked").field(&self.0.len()).finish()
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Stamp {
    kind: FileType,
    /// None for a folder: what lies in it changes it.
    file: Option<(Permissions, u64, Option<SystemTime>)>,
}

impl Looked {
    /// The files that were looked at.
    pub(crate) fn files(&self) -> Vec<RepoPath> {
        self.0.keys().cloned().collect()
    }
}

impl Repository {
    /// Looks how these files stand on the disk. Nothing is read of them, so it is quick for large ones too. One that is not there is known as such.
    ///
    /// # Errors
    /// If git fails, or `Unknown` if the app ends meanwhile.
    pub async fn look_at(&self, files: &[RepoPath]) -> Result<Looked, Failure> {
        let Some(root) = self.layout().root.clone() else { return Ok(Looked::default()) };
        let mut indexed = self.of_index_alone(files).await?;
        let files = files.to_vec();
        let look = move || {
            let look = |file: RepoPath| {
                let place = bytes::in_folder(&root, &file);
                let stamps = place.as_deref().map_or_else(Vec::new, stamps);
                // One with more than itself to look at is a repository.
                (file, place.filter(|_| stamps.len() > 1), stamps)
            };
            files.into_iter().map(look).collect::<Vec<_>>()
        };
        let found = tokio::task::spawn_blocking(look).await;
        let mut looks = BTreeMap::new();
        for (file, folder, stamps) in found.map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))? {
            let commit = match &folder {
                Some(folder) => self.stands_at(folder).await,
                None => None,
            };
            let indexed = indexed.remove(&file).flatten();
            looks.insert(file, Look { stamps, commit, indexed });
        }
        Ok(Looked(looks))
    }

    /// The commit a repository among the files stands at. Its branch can move without `HEAD`, and it need not keep a log. Nothing it says to start is started by this question.
    async fn stands_at(&self, folder: &Path) -> Option<ObjectId> {
        let command = self.git().command("rev-parse").at(folder, None).setting(NO_FOUND_BARE);
        let answer = command.options(&["--verify", "--quiet", "HEAD"]).run().await.ok()?;
        if answer.code == Some(0) { bytes::id(bytes::one_answer(&answer.stdout)) } else { None }
    }
}

/// Of the file itself, and of what moves in a repository when another commit is checked out there.
fn stamps(place: &Path) -> Vec<Option<Stamp>> {
    let own = stamp(place);
    let is_folder = own.as_ref().is_some_and(|own| own.kind.is_dir());
    let within = is_folder.then(|| git_dir(place)).flatten();
    std::iter::once(own).chain(within.into_iter().flat_map(|git| [stamp(&git.join("HEAD")), stamp(&git.join("logs/HEAD"))])).collect()
}

fn stamp(place: &Path) -> Option<Stamp> {
    let found = place.symlink_metadata().ok()?;
    let file = (!found.is_dir()).then(|| (found.permissions(), found.len(), found.modified().ok()));
    Some(Stamp { kind: found.file_type(), file })
}

/// Where the repository in this folder keeps its own files: `.git`, or where a file of this name leads (gitrepository-layout(5)).
fn git_dir(folder: &Path) -> Option<PathBuf> {
    let git = folder.join(".git");
    let found = git.symlink_metadata().ok()?;
    if !found.is_file() {
        return Some(git);
    }
    // A longer one leads nowhere.
    let said = (found.len() < 1 << 16).then(|| fs::read(&git).ok()).flatten()?;
    Some(folder.join(bytes::path(said.strip_prefix(b"gitdir: ")?.trim_ascii_end())?))
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, reason = "a failing step of a test is a failing test")]

    use super::*;

    #[test]
    fn a_file_that_was_written_looks_different() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        let gone = stamps(&file);
        fs::write(&file, "one").unwrap();
        let there = stamps(&file);
        assert!(gone != there && there == stamps(&file));
        fs::write(&file, "two and more").unwrap();
        assert!(there != stamps(&file));
        // As many bytes, a moment later.
        let (now, later) = (stamps(&file), SystemTime::now() + std::time::Duration::from_secs(10));
        fs::File::options().append(true).open(&file).unwrap().set_modified(later).unwrap();
        assert!(now != stamps(&file));
    }

    #[test]
    fn of_a_repository_only_its_commit_counts() {
        let folder = tempfile::tempdir().unwrap();
        let (part, modules) = (folder.path().join("part"), folder.path().join("modules"));
        fs::create_dir(&part).unwrap();
        fs::create_dir_all(modules.join("logs")).unwrap();
        fs::write(part.join(".git"), "gitdir: ../modules\n").unwrap();
        fs::write(modules.join("HEAD"), "ref: refs/heads/main\n").unwrap();
        fs::write(modules.join("logs/HEAD"), "one\n").unwrap();
        let before = stamps(&part);
        fs::write(part.join("new"), "1").unwrap();
        assert!(before == stamps(&part));
        fs::write(modules.join("logs/HEAD"), "one\ntwo\n").unwrap();
        assert!(before != stamps(&part));
    }
}
