//! Fetching, pulling and pushing.
//!
//! *Can lose*: with force, commits at the remote. It is only done if the remote stands where the user saw it (`--force-with-lease=<ref>:<commit>`), and those
//! commits are behind an [`Undo`](super::Undo) if they are here. Nothing here is ever lost by fetching: only what is known of the remote changes.
//! *Cut off*: git writes what it knows of a remote only when all of it has come. After a push that was cut off nobody knows here whether the remote has done it,
//! so what it may have lost stays kept.

use std::path::PathBuf;

use asya_for_git_model::{
    BranchName, Failure, FailureKind, ObjectId, RefName, Remote, RemoteAddress, RemoteName, Revision, TagName, Transport,
};

use super::{Control, Course, Joined, MergeKind, Takes, keep::Record};
use crate::{
    ConfigKey, Repository,
    read::config::Entry,
    run::{Command, Raw, Words},
};

/// How fetching one remote ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Fetched {
    /// The remote.
    pub remote: RemoteName,
    /// What went wrong.
    pub failure: Option<Failure>,
}

/// How two lines of history are joined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Pull {
    /// By a merge.
    Merge,
    /// The own commits are made again after those of the remote.
    Rebase,
    /// Not at all: only if there are no own commits.
    FastForwardOnly,
}

/// How a pull ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Pulled {
    /// As a merge or a rebase does.
    Joined(Joined),
    /// Both sides have commits, and neither the user nor the configuration (`pull.rebase`, `pull.ff`) says how to join them.
    Diverged {
        /// Commits only here.
        ahead: u32,
        /// Commits only there.
        behind: u32,
    },
}

/// Where the ref at the remote has to stand so that it may be replaced.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lease {
    /// At the commit the user saw there.
    At(ObjectId),
    /// It must not exist.
    Nothing,
}

/// What is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Push {
    /// Where to.
    pub remote: RemoteName,
    /// A branch and its name there.
    pub branch: Option<(BranchName, BranchName)>,
    /// The branch follows that one from now on: it is published.
    pub follow: bool,
    /// Tags that go along.
    pub tags: Vec<TagName>,
    /// Replaces what is there. Only after a question.
    pub force: Option<Lease>,
    /// `pre-push` runs. With or without it the contents of large files (Git LFS) go first.
    pub hooks: bool,
}

/// Git would also fetch and push for submodules that only a commit at the remote names.
const NO_SUBMODULES: &str = "--recurse-submodules=no";

impl Repository {
    /// Fetches one remote, or all one after the other.
    ///
    /// # Errors
    /// `Cancelled`, or if the remotes can't be read. What goes wrong with one stands with it.
    pub async fn fetch(&self, only: Option<&RemoteName>, prune: bool, control: &Control) -> Result<Vec<Fetched>, Failure> {
        let course = Course::begin(self, control).await?;
        let mut all = Vec::new();
        for remote in self.remotes().await?.into_iter().filter(|remote| only.is_none_or(|only| remote.name == *only)) {
            course.go_on()?;
            let failure = course.fetch(&remote, prune).await.err();
            if failure.as_ref().is_some_and(|failure| failure.kind == FailureKind::Cancelled) {
                return Err(Failure::new(FailureKind::Cancelled));
            }
            all.push(Fetched { remote: remote.name, failure });
        }
        Ok(all)
    }

    /// Fetches what the branch follows and joins it. Without `how` the user's configuration decides.
    ///
    /// # Errors
    /// `NotFound` if it follows nothing or that is gone, `WouldOverwrite` if files have changes, those of fetching, and `BehindRemote` if only going forward was
    /// wanted and there are own commits.
    pub async fn pull(&self, how: Option<Pull>, control: &Control) -> Result<Pulled, Failure> {
        let course = Course::begin(self, control).await?;
        super::nothing_waits(&course.status().await?)?;
        let (_, upstream) = course.followed().await?;
        course.fetch(&course.remote(&upstream.remote).await?, false).await?;
        let (branch, upstream) = course.followed().await?;
        if !upstream.exists {
            return Err(Failure::new(FailureKind::NotFound));
        }
        let there = upstream.branch.to_ref_at(&upstream.remote);
        let there = match course.at(Some(&there)).await? {
            Some(id) => id,
            None => course.upstream_of(&branch).await?,
        };
        let (how, merges) = match how {
            Some(how) => (Some(how), false),
            None => course.configured_pull(&branch).await?,
        };
        let kind = match (upstream.ahead, upstream.behind, how) {
            (_, 0, _) => return Ok(Pulled::Joined(Joined::UpToDate)),
            (0, _, _) => MergeKind::FastForward,
            (_, _, Some(Pull::FastForwardOnly)) => return Err(Failure::new(FailureKind::BehindRemote)),
            (_, _, Some(Pull::Merge)) => MergeKind::Merge,
            (_, _, Some(Pull::Rebase)) => return course.rebase(&there, merges, Takes::Pull).await.map(Pulled::Joined),
            (ahead, behind, None) => return Ok(Pulled::Diverged { ahead, behind }),
        };
        let name = [&b"remote-tracking branch '"[..], upstream.remote.as_bytes(), b"/", upstream.branch.as_bytes(), b"'"].concat();
        course.merge(&there, &name, kind, true, Takes::Pull).await.map(Pulled::Joined)
    }

    /// Sends a branch and tags.
    ///
    /// # Errors
    /// `BehindRemote` if the remote has commits that are not here, `LeaseLost` if it is not where the user saw it, `RefusedByRule`, `SecretFound`,
    /// `FileTooLarge`, `NoPermission`, `Hook`. A branch can have arrived although a tag was refused.
    pub async fn push(&self, push: &Push, control: &Control) -> Result<Option<u64>, Failure> {
        let course = Course::begin(self, control).await?;
        let command = course.push_to(&push.remote).await?;
        let branch = push.branch.iter().map(|(from, _)| from.to_ref());
        let refs: Vec<_> = branch.chain(push.tags.iter().map(TagName::to_ref)).collect();
        course.send_contents(&push.remote, course.is_folder(&push.remote).await?, &refs, push.hooks).await?;
        let mut kept = None;
        if let Some(Lease::At(seen)) = &push.force {
            let mut record = Record::new(&course, Takes::ForcePush);
            record.kept.push(seen.clone());
            record.finished = true;
            kept = Some(course.keep(record).await?);
        }
        // `push.followTags` of the user is for branches. Who sends a tag by its name means that one.
        let named_alone = push.branch.is_none();
        let command = [(push.follow, "--set-upstream"), (!push.hooks, "--no-verify"), (named_alone, "--no-follow-tags")]
            .into_iter()
            .filter(|(chosen, _)| *chosen)
            .fold(command, |command, (_, option)| command.option(option));
        let command = match (&push.force, &push.branch) {
            (Some(lease), Some((_, to))) => {
                let seen = if let Lease::At(seen) = lease { seen.as_str() } else { "" };
                command.glued("--force-with-lease=", &Raw(&[to.to_ref().as_bytes(), b":", seen.as_bytes()].concat()))
            }
            _ => command,
        };
        let branch = push.branch.iter().map(|(from, to)| [from.to_ref().as_bytes(), b":", to.to_ref().as_bytes()].concat());
        let tags = push.tags.iter().map(|tag| [tag.to_ref().as_bytes(), b":", tag.to_ref().as_bytes()].concat());
        let command = branch.chain(tags).fold(command.value(&push.remote), |command, what| command.value(&Raw(&what)));
        match (course.hooked(command).await, kept) {
            (Ok(_), kept) => Ok(kept.map(|kept| kept.number)),
            (Err(failure), kept) => {
                // The branch can have arrived and one of the tags been refused.
                if let Some(kept) = kept.filter(|_| push.tags.is_empty() && is_refusal(&failure)) {
                    course.forget(&kept).await?;
                }
                Err(failure)
            }
        }
    }

    /// Adds a remote. Nothing is fetched yet.
    ///
    /// # Errors
    /// `Exists` if there is one of this name.
    pub async fn add_remote(&self, name: &RemoteName, address: &RemoteAddress, control: &Control) -> Result<(), Failure> {
        Course::begin(self, control).await?.add_remote(name, address).await
    }

    /// Gives a remote another address.
    ///
    /// # Errors
    /// `NotFound` if there is no such remote.
    pub async fn change_remote(&self, name: &RemoteName, address: &RemoteAddress, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        if !self.remotes().await?.iter().any(|remote| remote.name == *name) {
            return Err(Failure::new(FailureKind::NotFound));
        }
        course.changing("remote").option("set-url").value(name).value(address).done().await?;
        Ok(())
    }

    /// Removes a remote and what was fetched from it. Branches that follow it stay and follow nothing then.
    ///
    /// # Errors
    /// `NotFound` if there is no such remote.
    pub async fn remove_remote(&self, name: &RemoteName, control: &Control) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        if !self.remotes().await?.iter().any(|remote| remote.name == *name) {
            return Err(Failure::new(FailureKind::NotFound));
        }
        let mut record = Record::new(&course, Takes::RemoveRemote);
        let below = [&b"refs/remotes/"[..], name.as_bytes(), b"/"].concat();
        let refs =
            self.command("for-each-ref").option("--format=%(refname)%00%(objectname)%00%(symref)%00").value(&Raw(&below)).done().await?;
        for found in crate::bytes::records(&refs.stdout, 3)? {
            // `origin/HEAD` only points to another one.
            if let (Ok(name), Some(id), b"") = (RefName::new(found[0]), crate::bytes::id(found[1]), found[2]) {
                record = record.moving(Some(name), Some(id), None);
            }
        }
        let own = course.own_settings().await?;
        let prefix = format!("remote.{}.", String::from_utf8_lossy(name.as_bytes()));
        let followers: Vec<_> = own
            .iter()
            .filter(|entry| entry.key.starts_with("branch.") && entry.value == name.as_bytes())
            .filter_map(|entry| entry.key.strip_suffix(".remote"))
            .map(|branch| [format!("{branch}.remote"), format!("{branch}.merge")])
            .collect();
        // Git also takes away where branches are pushed to, if that is this remote (2.39: `builtin/remote.c`).
        let pushes = |entry: &Entry| {
            let key = &entry.key;
            entry.value == name.as_bytes() && (key == "remote.pushdefault" || (key.starts_with("branch.") && key.ends_with(".pushremote")))
        };
        let goes = |entry: &Entry| {
            entry.key.starts_with(&prefix) || followers.iter().flatten().any(|follower| *follower == entry.key) || pushes(entry)
        };
        record.settings = own.iter().filter(|entry| goes(entry)).map(|entry| (entry.key.clone(), entry.value.clone())).collect();
        let kept = course.keep(record).await?;
        if let Err(failure) = course.changing("remote").option("remove").value(name).done().await {
            course.forget(&kept).await?;
            return Err(failure);
        }
        course.finish(kept).await
    }
}

impl Course<'_> {
    /// A command that changes the configuration or files and is not stopped: it is short, or what it leaves in the middle could not be put in order.
    pub(super) fn changing(&self, name: &'static str) -> Command {
        self.repository.command(name).writes()
    }

    pub(super) async fn add_remote(&self, name: &RemoteName, address: &RemoteAddress) -> Result<(), Failure> {
        self.changing("remote").option("add").value(name).value(address).done().await?;
        Ok(())
    }

    pub(super) async fn remote(&self, name: &RemoteName) -> Result<Remote, Failure> {
        let found = self.repository.remotes().await?.into_iter().find(|remote| remote.name == *name);
        found.ok_or_else(|| Failure::new(FailureKind::NotFound))
    }

    /// A command that goes to this address, if the app opens addresses of its kind.
    pub(super) fn reaching(&self, name: &'static str, address: Option<&RemoteAddress>) -> Result<Command, Failure> {
        let address = address.ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let command = self.control.asks(self.command(name)).option("--progress");
        if address.transport() != Transport::Local {
            return Ok(command.reaches(false).option(NO_SUBMODULES));
        }
        if !self.control.folders {
            return Err(Failure::new(FailureKind::FolderNotChosen(PathBuf::from(address.to_git()))));
        }
        // The user chose this folder, but not those that its submodules name.
        Ok(command.reaches(true).option(NO_SUBMODULES))
    }

    pub(super) async fn fetch(&self, remote: &Remote, prune: bool) -> Result<(), Failure> {
        let command = self.reaching("fetch", remote.fetch.as_ref())?;
        let command = if prune { command.option("--prune") } else { command };
        let command = if self.control.tidies { command } else { command.option("--no-auto-maintenance") };
        self.fetched(command.value(&remote.name)).await?;
        let is_folder = remote.fetch.as_ref().is_some_and(|address| address.transport() == Transport::Local);
        if self.control.submodules && !is_folder { self.fetch_for_submodules(remote).await } else { Ok(()) }
    }

    /// Fetches in each submodule that is checked out and whose next commit, as the branch at this remote has it, is not here. Git would do the same by itself, but
    /// also for submodules that only a commit at the remote names, with whatever lies in `.git/modules` under their name.
    async fn fetch_for_submodules(&self, remote: &Remote) -> Result<(), Failure> {
        let parts = self.repository.checked_out_submodules().await?;
        let Some(upstream) = self.status().await?.upstream.filter(|upstream| upstream.exists && upstream.remote == remote.name) else {
            return Ok(());
        };
        if parts.is_empty() {
            return Ok(());
        }
        let there = Revision::Ref(upstream.branch.to_ref_at(&upstream.remote));
        let tree = self.repository.command("ls-tree").options(&["-r", "-z", "--full-tree"]).end_of_options().value(&there).done().await?;
        let named = tree.stdout.split(|&byte| byte == 0).filter_map(|line| {
            let (id, path) = crate::bytes::split_once(line.strip_prefix(b"160000 commit ")?, b'\t')?;
            Some((crate::bytes::id(id)?, parts.iter().find(|(own, _)| own.as_bytes() == path)?))
        });
        for (id, (path, folder)) in named {
            self.go_on()?;
            let look = self.repository.command_in(folder.clone(), "cat-file").option("-e").value(&Revision::Object(id));
            if look.done_with(&[0, 1, 128]).await?.code == Some(0) {
                continue;
            }
            let command = self.control.asks(self.control.over(self.repository.command_in(folder.clone(), "fetch"))).option("--progress");
            self.fetched(command.reaches(false).option(NO_SUBMODULES)).await.map_err(|mut failure| {
                failure.details = format!("In the submodule {path}: {}", failure.details);
                failure
            })?;
        }
        Ok(())
    }

    /// Runs a command that fetches. It has the way to the sign-in in its environment, and a hook of the repository would see it there (`reference-transaction` runs
    /// for each fetch), so it starts none. What is fetched only comes into refs of its own; the hooks for files and commits run when it is joined.
    pub(super) async fn fetched(&self, command: Command) -> Result<(), Failure> {
        let nothing = self.space()?;
        command.without_hooks(nothing.path()).done().await?;
        Ok(())
    }

    /// Fetches one ref, to a ref here or only to `FETCH_HEAD`.
    pub(super) async fn fetch_one(&self, remote: &RemoteName, from: &RefName, to: Option<&RefName>) -> Result<(), Failure> {
        let remote = self.remote(remote).await?;
        let mut what = from.as_bytes().to_vec();
        if let Some(to) = to {
            what = [&b"+"[..], &what[..], b":", to.as_bytes()].concat();
        }
        self.fetched(self.reaching("fetch", remote.fetch.as_ref())?.value(&remote.name).value(&Raw(&what))).await
    }

    /// Whether what is sent to this remote goes to a folder of this computer.
    async fn is_folder(&self, name: &RemoteName) -> Result<bool, Failure> {
        let remote = self.remote(name).await?;
        Ok(remote.push.as_ref().or(remote.fetch.as_ref()).is_some_and(|address| address.transport() == Transport::Local))
    }

    async fn push_to(&self, name: &RemoteName) -> Result<Command, Failure> {
        let remote = self.remote(name).await?;
        Ok(self.reaching("push", remote.push.as_ref().or(remote.fetch.as_ref()))?.option("--porcelain"))
    }

    /// Deletes a ref at a remote. [`is_refusal`] says of a failure whether it is still there.
    pub(super) async fn delete_at_remote(&self, remote: &RemoteName, name: &RefName, seen: &ObjectId) -> Result<(), Failure> {
        let lease = [name.as_bytes(), b":", seen.as_str().as_bytes()].concat();
        let command = self.push_to(remote).await?.glued("--force-with-lease=", &Raw(&lease)).value(remote);
        self.hooked(command.value(&Raw(&[&b":"[..], name.as_bytes()].concat()))).await?;
        Ok(())
    }

    /// The commit a branch follows, also if it is kept under a name of the user's own (`remote.<name>.fetch`).
    async fn upstream_of(&self, branch: &RefName) -> Result<ObjectId, Failure> {
        let command = self.repository.command("for-each-ref").option("--format=%(upstream)").value(branch);
        let name =
            RefName::new(crate::bytes::one_answer(&command.done().await?.stdout)).map_err(|_| Failure::new(FailureKind::NotFound))?;
        self.commit_of(&Revision::Ref(name)).await
    }

    /// How to join, and whether a rebase makes merges again. `branch.<name>.rebase` counts more than `pull.rebase`, and `pull.ff` only where both say nothing, as in git-pull(1).
    async fn configured_pull(&self, branch: &RefName) -> Result<(Option<Pull>, bool), Failure> {
        let own = branch.as_bytes().strip_prefix(b"refs/heads/").unwrap_or_default();
        for key in [format!("branch.{}.rebase", String::from_utf8_lossy(own)), "pull.rebase".to_owned()] {
            let Ok(key) = ConfigKey::new(key) else { continue };
            if let Some(setting) = self.repository.setting(&key).await? {
                // `interactive` would open an editor, and there is one of our own for that.
                let merges = ["merges", "m"].contains(&setting.value.as_str());
                let no = ["false", "no", "off", "0"].iter().any(|word| setting.value.eq_ignore_ascii_case(word));
                return Ok((Some(if no { Pull::Merge } else { Pull::Rebase }), merges));
            }
        }
        let answer = self.repository.command("config").options(&["--get"]).value(&Words("pull.ff")).done_with(&[0, 1]).await?;
        let how = match crate::bytes::one_answer(&answer.stdout) {
            b"only" => Some(Pull::FastForwardOnly),
            b"" => None,
            _ => Some(Pull::Merge),
        };
        Ok((how, false))
    }
}

/// Whether it is sure that a push that failed has changed nothing at the remote: it was refused there, or it never got that far. When the connection broke or
/// it was stopped, the remote may have done it all the same.
pub(super) fn is_refusal(failure: &Failure) -> bool {
    if let FailureKind::Hook(name) = &failure.kind {
        // Others run when it is done.
        return name == "pre-push";
    }
    matches!(
        failure.kind,
        FailureKind::BehindRemote
            | FailureKind::LeaseLost
            | FailureKind::RefusedByRule(_)
            | FailureKind::SecretFound(_)
            | FailureKind::FileTooLarge(_)
            | FailureKind::NoPermission
            | FailureKind::SignIn(_)
            | FailureKind::NotFound
            | FailureKind::NotTrusted
            | FailureKind::Certificate(_)
            | FailureKind::HostUnknown(_)
            | FailureKind::HostChanged(_)
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_clear_no_is_a_refusal() {
        for kind in [FailureKind::LeaseLost, FailureKind::BehindRemote, FailureKind::NoPermission, FailureKind::Hook("pre-push".into())] {
            assert!(is_refusal(&Failure::new(kind)));
        }
        assert!(!is_refusal(&Failure::new(FailureKind::Hook("reference-transaction".into()))));
        for kind in [FailureKind::Cancelled, FailureKind::Offline, FailureKind::Unknown, FailureKind::ServiceTrouble(502)] {
            assert!(!is_refusal(&Failure::new(kind)));
        }
    }
}
