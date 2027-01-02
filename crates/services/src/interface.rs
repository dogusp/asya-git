//! What every service is asked.

use std::time::{Duration, SystemTime};

use asya_for_git_model::{
    AccountId, BranchName, Capabilities, Check, Comment, Failure, Issue, Mention, NewPullRequest, NewRepository, ObjectId, Owner,
    PullRequest, RefName, RemoteAddress, RemoteRepository, Review, Rules, Words,
};
use futures_util::future::BoxFuture;

use crate::{Mark, Page, Picture};

/// An answer that is on its way. Dropping it stops the call.
pub type Answer<'a, T> = BoxFuture<'a, Result<T, Failure>>;

/// One service at one server, as one account sees it.
///
/// A repository is named by its [`RemoteRepository`], which [`Service::repository`] finds by the address of a remote. Calls for what
/// [`Service::capabilities`] doesn't have give an empty answer, and [`Service::run_again`] a failure.
pub trait Service: Send + Sync {
    /// Whose sign-in is used.
    fn account(&self) -> &AccountId;

    /// The service's words for things.
    #[must_use]
    fn words(&self) -> Words {
        self.account().service.words()
    }

    /// What it can do.
    fn capabilities(&self) -> &Capabilities;

    /// How long whatever runs in the background should leave the service alone: it asked for that, or little of the hour's calls is left.
    /// None: it may ask. What the user asks for is not held back by the latter.
    fn rest(&self) -> Option<Duration>;

    /// Whether a remote at this address can be one of this server's. An own server may take SSH at a host of another name: that one is known once
    /// the service has told a repository with such an address, [`Service::repositories`] being the first to do so.
    fn knows(&self, address: &RemoteAddress) -> bool;

    /// The repositories the account belongs to, its own and those of its groups, page by page. Not every service tells here whether one is
    /// empty, and then its default branch may be the one it will open with.
    fn repositories<'a>(&'a self, after: Option<&'a Mark>) -> Answer<'a, Page<RemoteRepository>>;

    /// Under whom a repository can be put, the user first. Some services tell only at [`Service::create`] that it is not allowed.
    fn owners(&self) -> Answer<'_, Vec<Owner>>;

    /// Makes an empty repository.
    fn create<'a>(&'a self, new: &'a NewRepository) -> Answer<'a, RemoteRepository>;

    /// The repository behind the address of a remote.
    fn repository<'a>(&'a self, address: &'a RemoteAddress) -> Answer<'a, RemoteRepository>;

    /// Copies a repository to the user, or to one of [`Service::owners`], and waits until it can be cloned: some minutes for a large one.
    fn fork<'a>(&'a self, repository: &'a RemoteRepository, to: Option<&'a Owner>) -> Answer<'a, RemoteRepository>;

    /// The branch it opens with, asked anew. None while there are no commits.
    fn default_branch<'a>(&'a self, repository: &'a RemoteRepository) -> Answer<'a, Option<BranchName>>;

    /// The open pull requests, the last changed or newest first, page by page; with `from` those of a branch of that name, in forks too.
    fn pull_requests<'a>(
        &'a self,
        repository: &'a RemoteRepository,
        from: Option<&'a BranchName>,
        after: Option<&'a Mark>,
    ) -> Answer<'a, Page<PullRequest>>;

    /// The pull request with this number, open or not.
    fn pull_request<'a>(&'a self, repository: &'a RemoteRepository, number: u64) -> Answer<'a, PullRequest>;

    /// What to fetch for the commits of a pull request. None if the fork it came from is gone and the service keeps no copy.
    fn source(&self, repository: &RemoteRepository, pull_request: &PullRequest) -> Option<Source>;

    /// The page where the user finishes a new pull request.
    fn new_pull_request_page(&self, repository: &RemoteRepository, new: &NewPullRequest) -> String;

    /// The checks of a commit. None at all for a commit the service doesn't have.
    fn checks<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Checks>;

    /// Runs a check again. Only for those with [`Check::can_run_again`].
    fn run_again<'a>(&'a self, repository: &'a RemoteRepository, check: &'a Check) -> Answer<'a, ()>;

    /// What was said at a pull request since a time, the oldest first. A verdict whose time the service doesn't tell comes every time, before
    /// the others: [`Review::key`] says whether it is a new one.
    fn talk<'a>(&'a self, repository: &'a RemoteRepository, number: u64, since: SystemTime) -> Answer<'a, Talk>;

    /// What a branch asks of those who push to it, as far as the service tells this account.
    fn rules<'a>(&'a self, repository: &'a RemoteRepository, branch: &'a BranchName) -> Answer<'a, Rules>;

    /// Open issues with these words in their title, or with this number; without words the last changed ones. Not all of them.
    fn issues<'a>(&'a self, repository: &'a RemoteRepository, words: &'a str) -> Answer<'a, Vec<Issue>>;

    /// People with these words in their names who can be mentioned. Not all of them.
    fn people<'a>(&'a self, repository: &'a RemoteRepository, words: &'a str) -> Answer<'a, Vec<Mention>>;

    /// The address of a page. None if the service has no such page.
    fn page(&self, repository: &RemoteRepository, place: Place<'_>) -> Option<String>;

    /// The page where the user takes the app's access back.
    fn permissions_page(&self) -> String;

    /// Where the user lets the application with this id see what belongs to an organisation, or asks its owners for it. None where groups don't
    /// have to allow an application, so that nothing of theirs is hidden.
    fn groups_page(&self, _application: &str) -> Option<String> {
        None
    }

    /// The address of the picture of a commit's author, for [`Service::picture`]. None if there is none, or only at a third party.
    fn author_picture<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Option<String>>;

    /// A picture at the service's own servers; any other address is refused. No sign-in goes with the question.
    fn picture<'a>(&'a self, address: &'a str) -> Answer<'a, Picture>;
}

/// A page of a repository.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Place<'a> {
    /// Its first one.
    Repository,
    /// The files of a branch.
    Branch(&'a BranchName),
    /// A commit.
    Commit(&'a ObjectId),
    /// What `from` has that `into` doesn't.
    Comparison {
        /// The branch that is compared with.
        into: &'a BranchName,
        /// The branch that is looked at.
        from: &'a BranchName,
    },
    /// Where an issue is written.
    NewIssue,
}

/// Where the commits of a pull request are fetched.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Source {
    /// From a ref the service keeps in the repository itself, whatever becomes of the fork.
    Ref(RefName),
    /// From a branch of another repository.
    Branch(RemoteAddress, BranchName),
}

/// The checks of a commit.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Checks {
    /// Those that are told.
    pub all: Vec<Check>,
    /// There are more, or there may be: the service keeps something from this account, the list is too long, or a part of it can't be read. So
    /// nobody may say from these that everything passed.
    pub is_partial: bool,
}

/// What was said at a pull request.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Talk {
    /// Verdicts, and words that came with them.
    pub reviews: Vec<Review>,
    /// Comments, those at lines of the diff too.
    pub comments: Vec<Comment>,
}

impl Talk {
    /// Only what is not older, the oldest first, each once.
    pub(crate) fn since(mut self, since: SystemTime) -> Self {
        self.reviews.retain(|review| review.time.is_none_or(|time| time >= since));
        self.reviews.sort_by(|a, b| (a.time, &a.key).cmp(&(b.time, &b.key)));
        self.reviews.dedup_by(|a, b| a.key == b.key);
        self.comments.retain(|comment| comment.time >= since);
        self.comments.sort_by(|a, b| (a.time, &a.key).cmp(&(b.time, &b.key)));
        self.comments.dedup_by(|a, b| a.key == b.key);
        self
    }
}
