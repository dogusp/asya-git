//! Which addresses a command goes to, and whose sign-in goes along: that of each address's own server, and no other.

use asya_for_git_git::{Control, Git};
use asya_for_git_helper::Ssh;
use asya_for_git_model::{Failure, Progress, Remote, RemoteAddress, RemoteName, Status};
use tokio::sync::mpsc::{Sender, UnboundedSender};
use tokio_util::sync::CancellationToken;

use crate::{
    Command, Repo,
    questions::{self, Attended},
    repo::the_remote,
};

/// What every run of git of one command has in common.
pub(crate) struct Line {
    pub(crate) git: Git,
    pub(crate) ssh: Ssh,
    /// The user may be asked.
    pub(crate) asks: bool,
    /// The repository has a say in who is believed, so our sign-in stays out of it.
    pub(crate) loosens: bool,
    pub(crate) stop: CancellationToken,
    pub(crate) progress: UnboundedSender<Progress>,
    /// Hears what hooks say.
    pub(crate) lines: Option<Sender<String>>,
}

impl Line {
    /// The way to these addresses. Without `may_sign_in` only a passphrase can be asked for, as to sign a commit.
    pub(crate) fn to(&self, repo: &Repo, addresses: Vec<RemoteAddress>, may_sign_in: bool) -> Result<(Control, Option<Attended>), Failure> {
        let account = if may_sign_in && !self.loosens { repo.account_at(&addresses) } else { None };
        let core = &repo.0.core;
        let attended = questions::attend(core, &self.git, Some(repo.0.id), account, addresses, self.ssh, self.asks)?;
        let control = Control {
            cancel: self.stop.clone(),
            progress: Some(self.progress.clone()),
            lines: self.lines.clone(),
            asking: attended.as_ref().map(|attended| attended.asking.clone()),
            folders: core.saved(repo.0.id).is_ok_and(|saved| saved.folder_remotes),
            submodules: self.asks,
            tidies: self.asks,
        };
        Ok((control, attended))
    }
}

/// Where this command goes. If it names no remote, it is any from which something that is missing here may be fetched, the repository's own one first.
pub(crate) fn addresses_of(command: &Command, remotes: &[Remote], status: Option<&Status>) -> Vec<RemoteAddress> {
    let named = |name: &RemoteName| remotes.iter().find(|remote| remote.name == *name);
    let to = |name: &RemoteName| named(name).and_then(|remote| remote.push.clone().or_else(|| remote.fetch.clone())).into_iter().collect();
    let from = |name: &RemoteName| named(name).and_then(|remote| remote.fetch.clone()).into_iter().collect();
    let followed = status.and_then(|status| status.upstream.as_ref()).map(|upstream| &upstream.remote);
    match command {
        Command::Push { .. } | Command::ForcePush { .. } => followed.map(to).unwrap_or_default(),
        Command::Publish(name, _)
        | Command::PushTags { remote: name, .. }
        | Command::DeleteRemoteBranch(name, ..)
        | Command::DeleteTag(_, Some(name)) => to(name),
        Command::DeleteBranch(delete) => delete.at_remote.as_ref().map(|(name, ..)| to(name)).unwrap_or_default(),
        Command::Pull(_) | Command::PullInto(..) => followed.map(from).unwrap_or_default(),
        Command::CheckOutPullRequest(request, _) => request.address.clone().map_or_else(|| from(&request.remote), |address| vec![address]),
        _ => {
            let own = status.and_then(|status| the_remote(remotes, status));
            let (own, others): (Vec<_>, Vec<_>) = remotes.iter().partition(|remote| Some(&remote.name) == own.as_ref());
            own.into_iter().chain(others).filter_map(|remote| remote.fetch.clone()).collect()
        }
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{BranchName, Head, ObjectId, Upstream};

    use super::*;

    #[test]
    fn a_command_goes_only_where_its_remote_is() {
        let address = |address: &str| RemoteAddress::parse(address).unwrap();
        let name = |name: &str| RemoteName::new(name).unwrap();
        let branch = BranchName::new("main").unwrap();
        let (hub, lab, mirror) =
            (address("https://github.com/a/b"), address("https://gitlab.com/a/b"), address("https://mirror.example/a/b"));
        let remotes = [
            Remote { name: name("origin"), fetch: Some(hub.clone()), push: None },
            Remote { name: name("lab"), fetch: Some(lab.clone()), push: Some(mirror.clone()) },
        ];
        let seen = ObjectId::parse(&"a".repeat(40)).unwrap();
        let status = Status {
            head: Head::Branch(branch.clone(), seen.clone()),
            upstream: Some(Upstream { remote: name("lab"), branch: branch.clone(), exists: true, ahead: 1, behind: 0 }),
            changes: Vec::new(),
            cut_off: None,
            operation: None,
        };
        let of = |command: Command| addresses_of(&command, &remotes, Some(&status));
        assert_eq!(of(Command::Push { branch: branch.clone(), without_hooks: false }), std::slice::from_ref(&mirror));
        assert_eq!(of(Command::Pull(None)), std::slice::from_ref(&lab));
        assert_eq!(of(Command::Publish(name("origin"), branch.clone())), std::slice::from_ref(&hub));
        assert_eq!(of(Command::DeleteRemoteBranch(name("lab"), branch, seen)), [mirror]);
        assert_eq!(of(Command::PushTags { remote: name("gone"), tags: Vec::new(), hooks: true }), []);
        // What is missing in a partial clone can be at any of them, and most likely at the branch's own.
        assert_eq!(of(Command::Rebase(asya_for_git_model::Revision::Head)), [lab, hub]);
    }
}
