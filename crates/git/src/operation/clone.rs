//! New repositories: a clone, and one that begins here.
//!
//! *Can lose*: nothing. Neither writes over a file that is there.
//! *Cut off*: a clone grows in a folder of its own beside the wanted one and gets its name when it is whole. Only that folder is taken away again.

use std::{
    fs, io,
    path::{Path, PathBuf},
};

use asya_for_git_model::{BranchName, ChangeKind, CommitText, Failure, FailureKind, ObjectId, RemoteAddress, RepoPath, Transport};

use super::{CommitRequest, Control, Part, Picked};
use crate::{
    ConfigKey, Found, Git, Wanted, bytes,
    failure::of_system,
    run::{Folder, Words},
};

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
    /// `Exists` if the folder has something in it; `SignIn`, `NotFound`, `Offline`, `DiskFull`, `Hook` for a `post-checkout` of the user's
    /// template and the like. Nothing is left behind then.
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
        // A hook of the user's template would see the way to the sign-in, so nothing that has it starts one. They are installed all the same.
        let nothing = tempfile::Builder::new().prefix("no-hooks-").tempdir_in(beside.path()).map_err(refused)?;
        let asking = |name: &'static str, folder: &Path| {
            let command = control.asks(control.over(self.command(name).at(folder, None))).reaches(local);
            // One in the user's configuration is not kept away by a folder.
            command.without_hooks(nothing.path()).setting("hook.post-checkout.enabled=false")
        };
        let command = asking("clone", beside.path()).options(&["--progress", "--no-checkout"]);
        let command = match &request.branch {
            Some(branch) => command.glued("--branch=", branch),
            None => command,
        };
        // The user named this folder, but not those that its submodules name.
        let submodules = request.submodules && !local;
        let command = if submodules { command.option("--recurse-submodules") } else { command };
        command.end_of_options().value(&request.address).value(&Folder(&growing)).done().await?;
        let head = self.command("rev-parse").at(&growing, None).options(&["--verify", "--quiet", "HEAD"]).done_with(&[0, 1]).await?;
        // Without one it is a clone of an empty repository, or the branch of the server's `HEAD` is not there. Git checks nothing out then.
        if let Some(head) = bytes::id(bytes::one_answer(&head.stdout)) {
            // A filter such as Git LFS fetches here, so this needs the sign-in too.
            asking("checkout", &growing).option("--progress").done().await?;
            if submodules {
                asking("submodule", &growing).options(&["update", "--init", "--recursive", "--progress"]).done().await?;
            }
            self.after_checkout(&growing, &head, submodules, control).await?;
        }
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

    /// Runs `post-checkout` as git does at the end of a clone (githooks(5)), without the way to the sign-in. In a submodule git names the same commit twice.
    async fn after_checkout(&self, folder: &Path, head: &ObjectId, submodules: bool, control: &Control) -> Result<(), Failure> {
        const IN_SUBMODULE: &str = "git hook run --ignore-missing post-checkout -- \"$sha1\" \"$sha1\" 1";
        let command = |name: &'static str| control.over(self.command(name).at(folder, None));
        let nothing = "0".repeat(head.as_str().len());
        // `git hook` came with 2.36.
        let own = command("hook").options(&["run", "--ignore-missing", "post-checkout", "--"]);
        let mut runs = vec![own.value(&Words(&nothing)).value(head).value(&Words("1"))];
        if submodules {
            runs.push(command("submodule").options(&["--quiet", "foreach", "--recursive", IN_SUBMODULE]));
        }
        for run in runs {
            run.done().await.map_err(|failure| match failure.kind {
                FailureKind::Unknown => Failure { kind: FailureKind::Hook("post-checkout".into()), ..failure },
                _ => failure,
            })?;
        }
        Ok(())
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
            on: repository.status(1).await?.status.head.branch().cloned(),
            empty: files.is_empty(),
            files: files.into_iter().map(whole).collect(),
            looked: None,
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
    match folder.read_dir().map(|mut entries| entries.next().is_none()) {
        Ok(true) => Ok(()),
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
