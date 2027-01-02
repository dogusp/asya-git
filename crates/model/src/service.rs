//! What the services have in common. What only some of them have is a [`Capability`].

use std::{fmt, time::SystemTime};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::{BranchName, ObjectId, RemoteAddress};

/// A kind of service. Only `crates/auth` and `crates/services` look at it; everything else asks for a [`Capability`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ServiceKind {
    /// GitHub and GitHub Enterprise Server.
    GitHub,
    /// GitLab and servers of one's own.
    GitLab,
    /// Bitbucket Cloud.
    Bitbucket,
    /// Bitbucket Data Center.
    BitbucketDataCenter,
}

impl ServiceKind {
    /// Its name.
    #[must_use]
    pub fn name(self) -> &'static str {
        match self {
            Self::GitHub => "GitHub",
            Self::GitLab => "GitLab",
            Self::Bitbucket => "Bitbucket",
            Self::BitbucketDataCenter => "Bitbucket Data Center",
        }
    }

    /// The host of the public service. None if everybody runs their own.
    #[must_use]
    pub fn public_host(self) -> Option<&'static str> {
        match self {
            Self::GitHub => Some("github.com"),
            Self::GitLab => Some("gitlab.com"),
            Self::Bitbucket => Some("bitbucket.org"),
            Self::BitbucketDataCenter => None,
        }
    }

    /// Its words for things.
    #[must_use]
    pub fn words(self) -> Words {
        match self {
            Self::GitLab => Words { pull_request: "merge request", pull_requests: "merge requests", number: '!' },
            _ => Words { pull_request: "pull request", pull_requests: "pull requests", number: '#' },
        }
    }
}

/// How a service calls things.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Words {
    /// One of them.
    pub pull_request: &'static str,
    /// Several.
    pub pull_requests: &'static str,
    /// What stands before its number.
    pub number: char,
}

/// The server of a service: always HTTPS, with a port and a folder if it has them.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Host(String);

/// The address is no server we would send a sign-in to.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HostError {
    /// It can't be read.
    #[error("this is not the address of a server")]
    Unreadable,
    /// It is not HTTPS: everybody on the way could read the sign-in.
    #[error("the server has to be reached over https")]
    NotHttps,
    /// It has a name, password, question or fragment in it.
    #[error("only the address of the server, please")]
    TooMuch,
}

impl Host {
    /// Reads what somebody typed: `git.example`, `https://git.example:8443/gitlab/`.
    ///
    /// # Errors
    /// If it is no address, not HTTPS, or has more in it than a server's address.
    pub fn parse(typed: &str) -> Result<Self, HostError> {
        let typed = typed.trim();
        let whole = if typed.contains("://") { typed.to_owned() } else { format!("https://{typed}") };
        let url = Url::parse(&whole).map_err(|_| HostError::Unreadable)?;
        if url.scheme() != "https" {
            return Err(HostError::NotHttps);
        }
        if !url.username().is_empty() || url.password().is_some() || url.query().is_some() || url.fragment().is_some() {
            return Err(HostError::TooMuch);
        }
        let host = url.host_str().filter(|host| !host.is_empty() && !host.starts_with('-')).ok_or(HostError::Unreadable)?;
        let port = url.port().map(|port| format!(":{port}")).unwrap_or_default();
        Ok(Self(format!("{host}{port}{}", url.path().trim_end_matches('/'))))
    }

    /// Host, port and folder, without `https://`.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The name alone.
    #[must_use]
    pub fn name(&self) -> &str {
        let end = self.0.find('/').unwrap_or(self.0.len());
        let whole = &self.0[..end];
        match whole.rsplit_once(':') {
            Some((name, port)) if !port.contains(']') => name,
            _ => whole,
        }
    }

    /// The address, `https://…` without a slash at the end.
    #[must_use]
    pub fn url(&self) -> String {
        format!("https://{}", self.0)
    }

    /// Whether a sign-in for this server may be given to a remote over HTTPS: the same name, the same port
    /// and, for a server in a folder of its host, inside that folder.
    #[must_use]
    pub fn owns(&self, address: &RemoteAddress) -> bool {
        let Ok(url) = Url::parse(&self.url()) else { return false };
        address.transport() == crate::Transport::Https
            && address.host().is_some_and(|host| Some(host) == url.host_str())
            && address.port() == url.port()
            && address.path().strip_prefix(url.path().trim_end_matches('/')).is_some_and(|rest| rest.starts_with('/'))
    }
}

impl TryFrom<String> for Host {
    type Error = HostError;

    fn try_from(text: String) -> Result<Self, HostError> {
        Self::parse(&text)
    }
}

impl From<Host> for String {
    fn from(host: Host) -> Self {
        host.0
    }
}

impl fmt::Display for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for Host {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Host({})", self.0)
    }
}

/// Which account: a service, a server, and the id the service gave, which stays when somebody takes another name.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
pub struct AccountId {
    /// The kind of service.
    pub service: ServiceKind,
    /// The server.
    pub host: Host,
    /// The user's id there.
    pub user: String,
}

/// Somebody who is signed in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    /// Which one.
    pub id: AccountId,
    /// The name in addresses: `alexmoreau`.
    pub login: String,
    /// The name for people.
    pub name: String,
    /// Addresses the service knows, the best for commits first.
    pub emails: Vec<String>,
    /// The picture, at the service's own servers only.
    pub avatar: Option<String>,
}

/// What a service may or may not be able to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Capability {
    /// Make repositories.
    CreateRepository,
    /// Copy somebody's repository to one's own account.
    Fork,
    /// Pull requests.
    PullRequests,
    /// Pull requests that are not ready yet.
    Drafts,
    /// Checks of a commit.
    Checks,
    /// Run failed checks again.
    RunChecksAgain,
    /// The steps of a check.
    CheckSteps,
    /// Rules of a branch that can be read before a push.
    BranchRules,
    /// Issues.
    Issues,
    /// The people of a repository, to mention them.
    Mentions,
    /// Visible to everybody inside the server.
    InternalRepositories,
}

/// What one service at one server can do.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Capabilities(Vec<Capability>);

impl Capabilities {
    /// These.
    #[must_use]
    pub fn new(list: impl IntoIterator<Item = Capability>) -> Self {
        Self(list.into_iter().collect())
    }

    /// Whether it can.
    #[must_use]
    pub fn has(&self, capability: Capability) -> bool {
        self.0.contains(&capability)
    }
}

/// Who can see a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Visibility {
    /// Everybody.
    Public,
    /// Everybody who is signed in at this server.
    Internal,
    /// Only who was let in.
    Private,
}

/// What an owner is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum OwnerKind {
    /// The user.
    User,
    /// An organisation, group, workspace or project.
    Group,
}

/// Where a repository can be put.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Owner {
    /// How the service names it in a call.
    pub key: String,
    /// The name for people.
    pub name: String,
    /// What it is.
    pub kind: OwnerKind,
    /// Everybody sees what is put there, whatever is asked for: a public project at Data Center.
    pub is_public: bool,
}

/// A repository at a service.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteRepository {
    /// How the service names it in a call.
    pub key: String,
    /// Its owner, with every group: `harbour-team/lighthouse`.
    pub owner: String,
    /// Its name.
    pub name: String,
    /// A sentence about it.
    pub description: String,
    /// Who sees it.
    pub visibility: Visibility,
    /// The branch it opens with. None if it is empty or the service did not tell; [`RemoteRepository::is_empty`] says which.
    pub default_branch: Option<BranchName>,
    /// Whether it has no commit yet. None if the service did not tell.
    pub is_empty: Option<bool>,
    /// Address for HTTPS.
    pub https: RemoteAddress,
    /// Address for SSH.
    pub ssh: Option<RemoteAddress>,
    /// Its page.
    pub page: String,
    /// The one it was forked from, as `owner/name`.
    pub parent: Option<String>,
    /// Whether this account may push. None if the service did not tell: then a push may be tried, and nobody is told that it is or isn't allowed.
    pub can_push: Option<bool>,
    /// Nobody can push: it was put to rest.
    pub archived: bool,
}

/// A repository to be made.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewRepository {
    /// Whose it will be: [`Owner::key`].
    pub owner: String,
    /// Its name.
    pub name: String,
    /// A sentence about it.
    pub description: String,
    /// Who sees it.
    pub visibility: Visibility,
}

/// Where a pull request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PullRequestState {
    /// Open.
    Open,
    /// Open and not ready yet.
    Draft,
    /// Merged.
    Merged,
    /// Closed without a merge.
    Closed,
}

/// A pull or merge request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PullRequest {
    /// Its number.
    pub number: u64,
    /// Its title.
    pub title: String,
    /// Its text, in Markdown.
    pub body: String,
    /// Who opened it: [`Account::login`].
    pub author: String,
    /// When.
    pub opened: SystemTime,
    /// When something last happened.
    pub updated: SystemTime,
    /// Where it stands.
    pub state: PullRequestState,
    /// The branch it goes into.
    pub into: BranchName,
    /// The branch it comes from.
    pub from: BranchName,
    /// The newest commit of that branch.
    pub head: ObjectId,
    /// The repository it comes from, if that is another one. None also if that one is gone.
    pub from_repository: Option<RemoteAddress>,
    /// It comes from another repository, whether that is still there or not.
    pub from_fork: bool,
    /// Its page.
    pub page: String,
    /// All its checks in one word. None if it has none.
    pub checks: Option<CheckState>,
}

/// A pull request to be made. It is finished at the service's page, as in GitHub Desktop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewPullRequest {
    /// The branch it goes into.
    pub into: BranchName,
    /// The branch it comes from.
    pub from: BranchName,
    /// The repository it comes from, if that is a fork.
    pub from_fork: Option<ForkName>,
}

/// How a fork is called: it may have another name than the repository it was made from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ForkName {
    /// Its owner, with every group.
    pub owner: String,
    /// Its name.
    pub name: String,
}

/// How a check stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum CheckState {
    /// Good.
    Passed,
    /// Left out, or without a result that counts.
    Skipped,
    /// Waits or runs.
    Running,
    /// Somebody has to do something.
    ActionNeeded,
    /// Stopped by somebody.
    Cancelled,
    /// Not good.
    Failed,
}

impl CheckState {
    /// One word for all: the worst of them. None for none.
    #[must_use]
    pub fn all(states: impl IntoIterator<Item = Self>) -> Option<Self> {
        states.into_iter().max()
    }
}

/// A step of a check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CheckStep {
    /// Its name.
    pub name: String,
    /// How it stands.
    pub state: CheckState,
    /// Its seconds, once it is over.
    pub seconds: Option<u64>,
}

/// A check of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    /// How the service names it in a call.
    pub key: String,
    /// Its name.
    pub name: String,
    /// The group it belongs to, such as a workflow or a stage.
    pub group: Option<String>,
    /// How it stands.
    pub state: CheckState,
    /// A few words about it.
    pub summary: String,
    /// Its seconds, once it is over.
    pub seconds: Option<u64>,
    /// Its page.
    pub page: Option<String>,
    /// Its steps, where the service tells them.
    pub steps: Vec<CheckStep>,
    /// Whether it can be run again.
    pub can_run_again: bool,
}

/// What a reviewer said.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ReviewVerdict {
    /// Yes.
    Approved,
    /// Not like this.
    ChangesRequested,
    /// Only words.
    Commented,
}

/// A review of a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Review {
    /// How the service names it, to tell a new one from an old one.
    pub key: String,
    /// Who.
    pub author: String,
    /// What they said.
    pub verdict: ReviewVerdict,
    /// Their words.
    pub body: String,
    /// When. None if the service does not tell; a new one is told by its key.
    pub time: Option<SystemTime>,
    /// Its page.
    pub page: String,
}

/// A comment at a pull request.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Comment {
    /// How the service names it.
    pub key: String,
    /// Who.
    pub author: String,
    /// The words.
    pub body: String,
    /// When.
    pub time: SystemTime,
    /// Its page.
    pub page: String,
}

/// An issue, to write its number into a message.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    /// Its number.
    pub number: u64,
    /// Its title.
    pub title: String,
}

/// Somebody who can be mentioned.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mention {
    /// The name in addresses.
    pub login: String,
    /// The name for people.
    pub name: String,
    /// The address for a line about co-authors, where the service has one that may be used.
    pub email: Option<String>,
    /// The picture, at the service's own servers only.
    pub avatar: Option<String>,
}

/// What a branch asks of those who push to it, as far as the service tells.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a rule of its own")]
pub struct Rules {
    /// Nobody pushes to it directly.
    pub protected: bool,
    /// Changes come only through a pull request.
    pub needs_pull_request: bool,
    /// Commits have to be signed.
    pub needs_signature: bool,
    /// Nothing may be replaced.
    pub no_force_push: bool,
    /// Rules for messages, names or files, in words.
    pub others: Vec<String>,
    /// The service does not tell this account all of them, so nothing here says that something is allowed.
    pub is_partial: bool,
}

impl Rules {
    /// Whether a forced push will most likely be refused. It is not certain: a service can let some people through, and not each tells whom.
    #[must_use]
    pub const fn refuses_forced_push(&self) -> bool {
        self.no_force_push || self.protected || self.needs_pull_request
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_forced_push_is_refused_where_nobody_pushes_at_all() {
        assert!(Rules { no_force_push: true, ..Rules::default() }.refuses_forced_push());
        assert!(Rules { protected: true, ..Rules::default() }.refuses_forced_push());
        assert!(Rules { needs_pull_request: true, ..Rules::default() }.refuses_forced_push());
        let others = Rules { needs_signature: true, others: vec!["small letters".into()], is_partial: true, ..Rules::default() };
        assert!(!others.refuses_forced_push());
    }

    #[test]
    fn typed_servers_are_read() {
        for (typed, wanted) in [
            ("git.example", "git.example"),
            (" https://Git.Example/ ", "git.example"),
            ("https://git.example:8443/gitlab/", "git.example:8443/gitlab"),
            ("git.example:443", "git.example"),
        ] {
            assert_eq!(Host::parse(typed).map(String::from), Ok(wanted.to_owned()), "{typed}");
        }
        assert_eq!(Host::parse("https://git.example:8443/gitlab").unwrap().name(), "git.example");
        assert_eq!(Host::parse("https://[::1]:8443").unwrap().name(), "[::1]");
        assert_eq!(Host::parse("https://[::1]").unwrap().name(), "[::1]");
    }

    #[test]
    fn servers_that_would_leak_are_refused() {
        assert_eq!(Host::parse("http://git.example"), Err(HostError::NotHttps));
        assert_eq!(Host::parse("https://a:b@git.example"), Err(HostError::TooMuch));
        assert_eq!(Host::parse("https://git.example/?x"), Err(HostError::TooMuch));
        assert_eq!(Host::parse(""), Err(HostError::Unreadable));
        assert!(serde_json::from_str::<Host>("\"http://git.example\"").is_err());
    }

    #[test]
    fn a_sign_in_belongs_to_one_server() {
        let host = Host::parse("git.example").unwrap();
        let owns = |text: &str| host.owns(&RemoteAddress::parse(text).unwrap());
        assert!(owns("https://git.example/a/b"));
        assert!(owns("https://GIT.example:443/a/b"));
        for text in [
            "https://git.example:8443/a/b",
            "http://git.example/a/b",
            "https://git.example.evil.example/a/b",
            "https://evil.example/git.example/a",
            "https://sub.git.example/a/b",
            "git@git.example:a/b",
        ] {
            assert!(!owns(text), "{text}");
        }
        let port = Host::parse("git.example:8443/gitlab").unwrap();
        assert!(port.owns(&RemoteAddress::parse("https://git.example:8443/gitlab/a/b").unwrap()));
        for text in
            ["https://git.example:8443/other/a/b", "https://git.example:8443/gitlab-evil/a", "https://git.example:8443/gitlab/../other/a"]
        {
            assert!(!port.owns(&RemoteAddress::parse(text).unwrap()), "{text}");
        }
    }

    #[test]
    fn the_worst_check_counts() {
        use CheckState::{Failed, Passed, Running, Skipped};
        assert_eq!(CheckState::all([Passed, Running, Skipped]), Some(Running));
        assert_eq!(CheckState::all([Passed, Failed, Running]), Some(Failed));
        assert_eq!(CheckState::all([]), None);
    }

    #[test]
    fn capabilities_are_asked_for() {
        let some = Capabilities::new([Capability::Fork]);
        assert!(some.has(Capability::Fork));
        assert!(!some.has(Capability::Checks));
    }

    #[test]
    fn accounts_survive_the_disk() {
        let id = AccountId { service: ServiceKind::BitbucketDataCenter, host: Host::parse("git.example").unwrap(), user: "7".into() };
        let text = serde_json::to_string(&id).unwrap();
        assert_eq!(text, r#"{"service":"bitbucket-data-center","host":"git.example","user":"7"}"#);
        assert_eq!(serde_json::from_str::<AccountId>(&text).unwrap(), id);
    }
}
