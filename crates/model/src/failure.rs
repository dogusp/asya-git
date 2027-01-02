//! What can go wrong, in terms of what the user can do about it.

use std::{fmt, path::PathBuf};

use crate::{BranchName, RepoPath};

/// What went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FailureKind {
    /// The user stopped it.
    Cancelled,
    /// There is no `git`.
    GitMissing,
    /// `git` is older than what we need: the one found.
    GitTooOld(String),
    /// The folder is gone or is no repository any more.
    RepositoryGone(PathBuf),
    /// The folder belongs to somebody else and Git does not trust it.
    OwnedByOther(PathBuf),
    /// The repository's configuration would start programs and nobody has agreed to that yet.
    NotTrusted,
    /// Another program is working in it: its lock.
    Locked(PathBuf),
    /// The service wants a sign-in, or the one there is does not count any more.
    SignIn(String),
    /// This account may not do that.
    NoPermission,
    /// Nothing there under this address, or nothing this account may see.
    NotFound,
    /// The host did not answer.
    Offline,
    /// Its certificate can't be trusted.
    Certificate(String),
    /// Nobody confirmed the SSH host.
    HostUnknown(String),
    /// The key of the SSH host is another one than before.
    HostChanged(String),
    /// The remote has commits that are not here.
    BehindRemote,
    /// The remote moved since it was last looked at, so nothing was replaced there.
    LeaseLost,
    /// The branch is protected, or a rule at the service said no: its words.
    RefusedByRule(String),
    /// A secret was found in what was sent: the service's words.
    SecretFound(String),
    /// Files over the limit of the service.
    FileTooLarge(Vec<RepoPath>),
    /// Files have changes that would be written over.
    WouldOverwrite(Vec<RepoPath>),
    /// Something stopped and waits for the user to solve it.
    Conflicts(Vec<RepoPath>),
    /// There is nothing to commit.
    NothingToCommit,
    /// Nobody told Git a name and an address.
    NoIdentity,
    /// A hook said no: its name.
    Hook(String),
    /// The commit could not be signed.
    Signing,
    /// The branch has commits that are nowhere else.
    NotMerged(BranchName),
    /// Another worktree has the branch out.
    BranchElsewhere(PathBuf),
    /// Something of that name exists.
    Exists(String),
    /// A partial clone left contents out that are needed now.
    ContentMissing,
    /// The branch that is checked out is damaged: its ref can't be read. Never to be taken for a repository without commits.
    BranchDamaged,
    /// Git LFS is needed and not there.
    LfsMissing,
    /// The content of this large file (Git LFS) is not on this computer.
    LargeFileMissing(RepoPath),
    /// An attribute of the repository keeps this file out of Git LFS, whatever was asked for.
    KeptOutOfLfs(RepoPath),
    /// This hook of the user's own stands where Git LFS needs one, and does not call it: the contents of large files would never be sent.
    HookWithoutLfs(PathBuf),
    /// This hook would send the contents of large files, but it may not run, so Git passes over it.
    HookIsOff(PathBuf),
    /// Git looks for the hooks of this repository in this folder, which is not its own, and none there calls Git LFS.
    HooksElsewhere(PathBuf),
    /// The disk is full.
    DiskFull,
    /// The system did not allow it.
    AccessDenied(PathBuf),
    /// This system can't have a file of this name, such as `aux.c` on Windows, so what it says of the file counts for nothing.
    NoSuchName(RepoPath),
    /// The remote is this folder of the computer, and only the repository's configuration names it: the user has not chosen it.
    FolderNotChosen(PathBuf),
    /// There is no trash for this folder.
    NoTrash,
    /// The files changed while this was being done, so it was not finished.
    ChangedMeanwhile,
    /// The service asks us to wait: so many seconds.
    Wait(u64),
    /// The service itself has trouble.
    ServiceTrouble(u16),
    /// Something we don't know. Its text is in the details.
    Unknown,
}

/// What the user can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum WayOut {
    /// Try again.
    Retry,
    /// Sign in.
    SignIn,
    /// Pull first.
    Pull,
    /// Fetch and look.
    Fetch,
    /// Look at the conflicts.
    SolveConflicts,
    /// Put the changes aside.
    Stash,
    /// Do it without the hooks.
    WithoutHooks,
    /// Type name and address.
    SetIdentity,
    /// Say which `git`, or how to get it.
    GetGit,
    /// Agree to what the repository would start.
    Trust,
    /// Work in a copy of one's own.
    Fork,
    /// Find the folder again.
    Locate,
    /// Go to the other worktree.
    OpenWorktree,
    /// Remove the lock.
    RemoveLock,
    /// Agree to the folder that the remote is.
    UseFolder,
}

/// Something went wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Failure {
    /// What.
    pub kind: FailureKind,
    /// The full text of the program or service, for "Details". Whoever makes it takes every token out first.
    pub details: String,
}

impl Failure {
    /// Without details.
    #[must_use]
    pub fn new(kind: FailureKind) -> Self {
        Self { kind, details: String::new() }
    }

    /// With the text of whoever failed.
    #[must_use]
    pub fn with_details(kind: FailureKind, details: impl Into<String>) -> Self {
        Self { kind, details: details.into() }
    }

    /// With one more sentence in the details, about what is left behind.
    #[must_use]
    pub fn and(mut self, more: &str) -> Self {
        if !self.details.is_empty() {
            self.details.push('\n');
        }
        self.details.push_str(more);
        self
    }

    /// What the user can do, the best first.
    #[must_use]
    pub fn ways_out(&self) -> &'static [WayOut] {
        use FailureKind as K;
        match self.kind {
            K::GitMissing | K::GitTooOld(_) => &[WayOut::GetGit],
            K::RepositoryGone(_) => &[WayOut::Locate],
            K::OwnedByOther(_) | K::NotTrusted => &[WayOut::Trust],
            K::Locked(_) => &[WayOut::Retry, WayOut::RemoveLock],
            K::SignIn(_) | K::NotFound => &[WayOut::SignIn],
            K::NoPermission => &[WayOut::Fork, WayOut::SignIn],
            K::Offline
            | K::ServiceTrouble(_)
            | K::Wait(_)
            | K::ChangedMeanwhile
            | K::DiskFull
            | K::HookWithoutLfs(_)
            | K::HookIsOff(_)
            | K::HooksElsewhere(_) => &[WayOut::Retry],
            K::BehindRemote => &[WayOut::Pull],
            K::LeaseLost | K::ContentMissing => &[WayOut::Fetch],
            K::WouldOverwrite(_) => &[WayOut::Stash],
            K::Conflicts(_) => &[WayOut::SolveConflicts],
            K::NoIdentity => &[WayOut::SetIdentity],
            K::Hook(_) => &[WayOut::Retry, WayOut::WithoutHooks],
            K::BranchElsewhere(_) => &[WayOut::OpenWorktree],
            K::FolderNotChosen(_) => &[WayOut::UseFolder],
            K::Cancelled
            | K::Certificate(_)
            | K::HostUnknown(_)
            | K::HostChanged(_)
            | K::RefusedByRule(_)
            | K::SecretFound(_)
            | K::FileTooLarge(_)
            | K::NothingToCommit
            | K::Signing
            | K::NotMerged(_)
            | K::Exists(_)
            | K::BranchDamaged
            | K::LfsMissing
            | K::LargeFileMissing(_)
            | K::KeptOutOfLfs(_)
            | K::AccessDenied(_)
            | K::NoSuchName(_)
            | K::NoTrash
            | K::Unknown => &[],
        }
    }
}

impl fmt::Display for Failure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        use FailureKind as K;
        match &self.kind {
            K::Cancelled => write!(f, "It was stopped."),
            K::GitMissing => write!(f, "Git is not installed on this computer."),
            K::GitTooOld(found) => write!(f, "Git {found} is too old for Asya for Git."),
            K::RepositoryGone(folder) => write!(f, "The repository is no longer at {}.", folder.display()),
            K::OwnedByOther(folder) => write!(f, "{} belongs to another user of this computer.", folder.display()),
            K::NotTrusted => write!(f, "This repository would start programs, and you have not agreed to that yet."),
            K::Locked(_) => write!(f, "Another program is working in this repository."),
            K::SignIn(host) if host.is_empty() => write!(f, "Sign in to go on."),
            K::SignIn(host) => write!(f, "Sign in to {host} to go on."),
            K::NoPermission => write!(f, "Your account may not do this here."),
            K::NotFound => write!(f, "There is no such repository, or your account may not see it."),
            K::Offline => write!(f, "The server can't be reached."),
            K::Certificate(host) if host.is_empty() => write!(f, "The certificate of the server can't be trusted."),
            K::Certificate(host) => write!(f, "The certificate of {host} can't be trusted."),
            K::HostUnknown(host) if host.is_empty() => write!(f, "You have not confirmed the server."),
            K::HostUnknown(host) => write!(f, "You have not confirmed the server {host}."),
            K::HostChanged(host) if host.is_empty() => write!(f, "A server has another key than before. Somebody could be in between."),
            K::HostChanged(host) => write!(f, "The server {host} has another key than before. Somebody could be in between."),
            K::BehindRemote => write!(f, "The remote has commits that you don't have yet."),
            K::LeaseLost => write!(f, "The remote has changed since you last fetched. Nothing was replaced."),
            K::RefusedByRule(words) => write!(f, "The service refused it: {words}"),
            K::SecretFound(_) => write!(f, "The service found a secret in your commits and refused them."),
            K::FileTooLarge(files) => write!(f, "{} too large for the service.", count(files.len(), "file is", "files are")),
            K::WouldOverwrite(files) if files.is_empty() => write!(f, "You have changes that would be lost. Nothing was done."),
            K::Conflicts(files) if files.is_empty() => write!(f, "There are conflicts."),
            K::WouldOverwrite(files) => {
                write!(f, "{} changes that would be lost. Nothing was done.", count(files.len(), "file has", "files have"))
            }
            K::Conflicts(files) => write!(f, "{} conflicts.", count(files.len(), "file has", "files have")),
            K::NothingToCommit => write!(f, "There is nothing to commit."),
            K::NoIdentity => write!(f, "Git does not know your name and email address yet."),
            K::Hook(name) => write!(f, "The hook {name} refused it."),
            K::Signing => write!(f, "The commit could not be signed. Nothing was committed."),
            K::NotMerged(branch) => write!(f, "The branch {branch} has commits that are nowhere else."),
            K::BranchElsewhere(folder) => write!(f, "This branch is checked out in {}.", folder.display()),
            K::Exists(name) => write!(f, "{name} already exists."),
            K::ContentMissing => write!(f, "Some contents were left out when this repository was cloned. Fetch them to go on."),
            K::BranchDamaged => write!(f, "The branch you are on is damaged and can't be read. Nothing was changed."),
            K::LfsMissing => write!(f, "This repository needs Git LFS, which is not installed."),
            K::LargeFileMissing(file) => write!(f, "The content of the large file {file} is not on this computer."),
            K::KeptOutOfLfs(file) => {
                write!(f, "Another line about attributes in this repository keeps {file} out of Git LFS. Nothing was changed.")
            }
            K::HookWithoutLfs(hook) => write!(
                f,
                "Your own hook {} does not send large files. Add the line git lfs pre-push \"$@\" to it and try again. Nothing was changed.",
                hook.display()
            ),
            K::HookIsOff(hook) => write!(
                f,
                "The hook {} may not run, so large files would not be sent. Make it executable and try again. Nothing was changed.",
                hook.display()
            ),
            K::HooksElsewhere(folder) => write!(
                f,
                "The hooks of this repository are in {}, which is not its own folder, so nothing is written there. Make a hook pre-push in it with the line git lfs pre-push \"$@\" and try again. Nothing was changed.",
                folder.display()
            ),
            K::DiskFull => write!(f, "The disk is full."),
            K::AccessDenied(path) if path.as_os_str().is_empty() => write!(f, "The system does not allow access to a file that is needed."),
            K::AccessDenied(path) => write!(f, "The system does not allow access to {}.", path.display()),
            K::NoSuchName(file) => write!(
                f,
                "This system can't have a file with the name {file}, so nothing was committed. Take the check mark off it, and the rest goes in."
            ),
            K::FolderNotChosen(folder) => {
                write!(f, "The remote is a folder on this computer, {}. Use it only if you know whose it is.", folder.display())
            }
            K::NoTrash => write!(f, "There is no trash for this folder."),
            K::ChangedMeanwhile => write!(f, "The files changed in the meantime. Nothing was done."),
            K::Wait(seconds) => {
                write!(f, "The service asks to wait for {}.", count(usize::try_from(*seconds).unwrap_or(usize::MAX), "second", "seconds"))
            }
            K::ServiceTrouble(status) => write!(f, "The service has trouble (error {status})."),
            K::Unknown => write!(f, "Something went wrong."),
        }
    }
}

impl std::error::Error for Failure {}

fn count(number: usize, one: &str, many: &str) -> String {
    format!("{number} {}", if number == 1 { one } else { many })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_and_words_agree() {
        let file = |name: &str| RepoPath::new(name).unwrap();
        let say = |kind| Failure::new(kind).to_string();
        assert_eq!(say(FailureKind::Conflicts(vec![file("a")])), "1 file has conflicts.");
        assert_eq!(say(FailureKind::FileTooLarge(vec![file("a"), file("b")])), "2 files are too large for the service.");
        assert_eq!(say(FailureKind::Conflicts(Vec::new())), "There are conflicts.");
        assert!(say(FailureKind::KeptOutOfLfs(file("art/bow.psd"))).contains("keeps art/bow.psd out of Git LFS"));
        assert!(say(FailureKind::HookWithoutLfs("/boats/pre-push".into())).contains("git lfs pre-push \"$@\""));
        assert!(say(FailureKind::HookIsOff("/boats/pre-push".into())).contains("/boats/pre-push may not run"));
        assert!(say(FailureKind::HooksElsewhere("/boats/hooks".into())).contains("are in /boats/hooks, which"));
        let nameless = say(FailureKind::NoSuchName(file("aux.c")));
        assert!(nameless.contains("the name aux.c, so nothing was committed") && nameless.ends_with("the rest goes in."));
        assert_eq!(say(FailureKind::Wait(1)), "The service asks to wait for 1 second.");
        assert_eq!(say(FailureKind::AccessDenied("".into())), "The system does not allow access to a file that is needed.");
    }

    /// Which server it is, is not always known, or not certain.
    #[test]
    fn a_server_without_a_name_leaves_no_gap() {
        for kind in [FailureKind::SignIn, FailureKind::Certificate, FailureKind::HostUnknown, FailureKind::HostChanged] {
            let (named, unnamed) = (Failure::new(kind("git.example".into())).to_string(), Failure::new(kind(String::new())).to_string());
            assert!(named.contains(" git.example"), "{named}");
            assert!(!unnamed.contains("  ") && !unnamed.contains(" .") && unnamed.ends_with('.'), "{unnamed}");
        }
    }

    #[test]
    fn the_best_way_out_comes_first() {
        assert_eq!(Failure::new(FailureKind::BehindRemote).ways_out(), [WayOut::Pull]);
        assert_eq!(Failure::new(FailureKind::Hook("pre-commit".into())).ways_out()[0], WayOut::Retry);
        assert_eq!(Failure::new(FailureKind::FolderNotChosen("/srv/boat.git".into())).ways_out(), [WayOut::UseFolder]);
        assert!(Failure::new(FailureKind::HostChanged("git.example".into())).ways_out().is_empty());
    }

    #[test]
    fn details_are_kept_apart() {
        let failure = Failure::with_details(FailureKind::Unknown, "fatal: odd");
        assert_eq!(failure.to_string(), "Something went wrong.");
        assert_eq!(failure.details, "fatal: odd");
        assert_eq!(failure.and("A line stayed.").details, "fatal: odd\nA line stayed.");
        assert_eq!(Failure::new(FailureKind::DiskFull).and("A line stayed.").details, "A line stayed.");
    }
}
