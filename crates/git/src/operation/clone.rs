//! New repositories: a clone, and one that begins here.
//!
//! *Can lose*: nothing. Neither writes over a file that is there.
//! *Cut off*: a clone grows in a folder of its own beside the wanted one and gets its name when it is whole. Only that folder is taken away again.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use asya_for_git_model::{BranchName, ChangeKind, CommitText, Failure, FailureKind, RemoteAddress, RepoPath, Transport};

use super::{CommitRequest, Control, Part, Picked};
use crate::{ConfigKey, Found, Git, Wanted, bytes, failure::of_system, run::Folder};

/// What is cloned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CloneRequest {
    /// From where. A folder of this computer is taken, as the user names it here.
    pub address: RemoteAddress,
    /// The folder that will be the repository. It does not exist yet, or it is empty.
    pub folder: PathBuf,
    /// The branch that is checked out, if not the usual one.
    pub branch: Option<BranchName>,
    /// Its submodules too.
    pub submodules: bool,
}

/// A repository that begins.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRepository {
    /// Its folder. Files in it stay and are not committed.
    pub folder: PathBuf,
    /// Its first branch, if not the one the user's configuration names (`init.defaultBranch`) or `main`.
    pub branch: Option<BranchName>,
    /// Files it begins with, such as a README, `.gitignore` and a licence. One that is there already stays as it is.
    pub files: Vec<(RepoPath, Vec<u8>)>,
    /// The first commit, of these files.
    pub commit: Option<CommitText>,
}

/// A repository that was made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Created {
    /// Where it is.
    pub folder: PathBuf,
    /// Why there is no first commit, although one was wanted. The repository is there, and its files are changes.
    pub no_commit: Option<Failure>,
}

impl Git {
    /// Clones a repository and gives its folder.
    ///
    /// # Errors
    /// `Exists` if the folder has something in it; `SignIn`, `NotFound`, `Offline`, `DiskFull` and the like. Nothing is left behind then.
    pub async fn clone_repository(&self, request: &CloneRequest, control: &Control) -> Result<PathBuf, Failure> {
        free(&request.folder)?;
        let (Some(parent), Some(name)) = (request.folder.parent(), request.folder.file_name()) else {
            return Err(Failure::new(FailureKind::Exists(request.folder.display().to_string())));
        };
        let refused = |error: io::Error| of_system(&request.folder, &error);
        fs::create_dir_all(parent).map_err(refused)?;
        let beside = tempfile::Builder::new().prefix(".asya-for-git-clone-").tempdir_in(parent).map_err(refused)?;
        // It has the right name from the start, as programs that git starts may write it down.
        let growing = beside.path().join(name);
        let local = request.address.transport() == Transport::Local;
        let command = control.asks(control.over(self.command("clone").at(beside.path(), None))).reaches(local).option("--progress");
        let command = match &request.branch {
            Some(branch) => command.glued("--branch=", branch),
            None => command,
        };
        // The user named this folder, but not those that its submodules name.
        let command = if request.submodules && !local { command.option("--recurse-submodules") } else { command };
        command.end_of_options().value(&request.address).value(&Folder(&growing)).done().await?;
        if control.cancel.is_cancelled() {
            return Err(Failure::new(FailureKind::Cancelled));
        }
        // Not every system puts a folder in the place of an empty one. This takes away only an empty one.
        match fs::remove_dir(&request.folder) {
            Err(error) if error.kind() != io::ErrorKind::NotFound => {
                return Err(Failure::new(FailureKind::Exists(name.to_string_lossy().into_owned())));
            }
            _ => {}
        }
        fs::rename(&growing, &request.folder).map_err(refused)?;
        Ok(request.folder.clone())
    }

    /// Makes a new repository.
    ///
    /// # Errors
    /// `Exists` if the folder is a repository already, `AccessDenied`, `DiskFull`. The folder is as it was then.
    pub async fn create_repository(&self, new: &NewRepository, control: &Control) -> Result<Created, Failure> {
        let refused = |error: io::Error| of_system(&new.folder, &error);
        let git_dir = new.folder.join(".git");
        if git_dir.symlink_metadata().is_ok() {
            return Err(Failure::new(FailureKind::Exists(new.folder.display().to_string())));
        }
        let was_there = new.folder.is_dir();
        fs::create_dir_all(&new.folder).map_err(refused)?;
        let made = self.begin(new, control).await;
        let files = match made {
            Ok(files) => files,
            Err(failure) => {
                // All of it is ours: it was not there a moment ago.
                let _ = fs::remove_dir_all(&git_dir);
                if !was_there {
                    let _ = fs::remove_dir(&new.folder);
                }
                return Err(failure);
            }
        };
        let no_commit = match &new.commit {
            Some(text) => self.first_commit(&new.folder, text, files, control).await.err(),
            None => None,
        };
        Ok(Created { folder: new.folder.clone(), no_commit })
    }

    /// Gives the files that were written.
    async fn begin(&self, new: &NewRepository, control: &Control) -> Result<Vec<RepoPath>, Failure> {
        let usual = ConfigKey::new("init.defaultBranch").ok();
        let configured = match (&new.branch, &usual) {
            (None, Some(key)) => self.global_setting(key).await?.and_then(|name| BranchName::new(name).ok()),
            _ => None,
        };
        let main = || BranchName::new("main").ok();
        let command = control.over(self.command("init").at(&new.folder, None)).option("--quiet");
        let command = match new.branch.clone().or(configured).or_else(main) {
            Some(branch) => command.glued("--initial-branch=", &branch),
            None => command,
        };
        command.done().await?;
        let mut written: Vec<RepoPath> = Vec::new();
        for (path, content) in &new.files {
            match write_new(&new.folder, path, content) {
                Ok(true) => written.push(path.clone()),
                Ok(false) => {}
                Err(failure) => {
                    for path in written.iter().filter_map(|path| bytes::in_folder(&new.folder, path)) {
                        let _ = fs::remove_file(path);
                    }
                    return Err(failure);
                }
            }
        }
        Ok(written)
    }

    async fn first_commit(&self, folder: &Path, text: &CommitText, files: Vec<RepoPath>, control: &Control) -> Result<(), Failure> {
        let found = Found::look(self, folder).await?;
        // The user's own template can bring hooks. They are agreed to like all others, when the repository is opened.
        let programs = found.programs().await?;
        let repository = found.open(&programs, None)?;
        let whole = |path| Picked { file: Wanted { path, from: None, kind: ChangeKind::Added, untracked: true }, part: Part::Whole };
        let commit = CommitRequest {
            text: text.clone(),
            empty: files.is_empty(),
            files: files.into_iter().map(whole).collect(),
            seen: None,
            amend: false,
            sign_off: false,
            hooks: true,
        };
        repository.commit(&commit, control).await.map(|_| ())
    }
}

/// The folder is not there, or nothing is in it.
pub(super) fn free(folder: &Path) -> Result<(), Failure> {
    match folder.read_dir() {
        Ok(mut entries) if entries.next().is_none() => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::NotFound && folder.symlink_metadata().is_err() => Ok(()),
        Err(error) if error.kind() == io::ErrorKind::PermissionDenied => Err(of_system(folder, &error)),
        _ => Err(Failure::new(FailureKind::Exists(folder.display().to_string()))),
    }
}

/// Whether it was written: not if there is one already.
fn write_new(root: &Path, path: &RepoPath, content: &[u8]) -> Result<bool, Failure> {
    let place = bytes::in_folder(root, path).ok_or_else(|| Failure::new(FailureKind::AccessDenied(root.to_path_buf())))?;
    let refused = |error: io::Error| of_system(&place, &error);
    if let Some(folder) = place.parent() {
        fs::create_dir_all(folder).map_err(refused)?;
    }
    match fs::File::options().write(true).create_new(true).open(&place) {
        Ok(mut file) => {
            if let Err(error) = io::Write::write_all(&mut file, content) {
                let _ = fs::remove_file(&place);
                return Err(refused(error));
            }
            Ok(true)
        }
        Err(error) if error.kind() == io::ErrorKind::AlreadyExists => Ok(false),
        Err(error) => Err(refused(error)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_folder_is_free_only_without_anything_in_it() {
        let folder = tempfile::tempdir().unwrap();
        assert!(free(folder.path()).is_ok() && free(&folder.path().join("none")).is_ok());
        fs::write(folder.path().join("file"), "x").unwrap();
        assert!(free(folder.path()).is_err() && free(&folder.path().join("file")).is_err());
    }

    #[test]
    fn a_file_is_never_written_over() {
        let folder = tempfile::tempdir().unwrap();
        let path = RepoPath::new("a/file").unwrap();
        assert_eq!(write_new(folder.path(), &path, b"1"), Ok(true));
        assert_eq!(write_new(folder.path(), &path, b"2"), Ok(false));
        assert_eq!(fs::read(folder.path().join("a/file")).unwrap(), b"1");
    }
}
