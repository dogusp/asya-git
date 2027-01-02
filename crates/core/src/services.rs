//! Accounts, and what the service of a repository knows: pull requests, checks, rules, publishing.
//!
//! A service is asked only if somebody is signed in there. Everything that is missing is a failure or an answer that says it is partial; nothing here
//! turns "not told" into "none".

use std::{future::Future, sync::Arc, time::SystemTime};

use asya_for_git_auth::{AuthError, Client, Kept, Revoked, Server, SignIn, Stop};
use asya_for_git_git::PullBranch;
use asya_for_git_model::{
    Account, AccountId, BranchName, Capabilities, Check, Commit, Failure, FailureKind, Issue, Mention, NewPullRequest, NewRepository,
    ObjectId, Owner, PullRequest, Remote, RemoteAddress, RemoteName, RemoteRepository, RepositoryId, Rules, Status, Transport, Words,
};
use asya_for_git_services::{Checks, Mark, Page, Picture, Place, Service, Source, Talk, connect};
use asya_for_git_store::ForkUse;
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;

use crate::{Command, Core, Event, Outcome, Part, Repo, app::Inner, lock, possible::AtService};

/// The repository at its service, as one account sees it.
#[derive(Clone)]
pub(crate) struct At {
    address: RemoteAddress,
    account: AccountId,
    service: Arc<dyn Service>,
    repository: RemoteRepository,
}

/// A sign-in that waits for the user in the browser. Dropping it ends it.
pub struct SigningIn {
    core: Arc<Inner>,
    server: Server,
    sign_in: SignIn,
}

/// What a repository is published as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Publish {
    /// Who publishes it.
    pub account: AccountId,
    /// What is made at the service.
    pub new: NewRepository,
    /// The remote is reached over SSH with the user's own key, not over HTTPS with the sign-in.
    pub over_ssh: bool,
}

/// The account whose sign-in belongs to these remotes: the one that was chosen, if it is still there; else one of the same server, and of several the one
/// whose name stands in the address.
pub(crate) fn account_for(chosen: Option<&AccountId>, addresses: &[RemoteAddress], accounts: &[Account]) -> Option<AccountId> {
    if let Some(chosen) = chosen.filter(|chosen| accounts.iter().any(|account| account.id == **chosen)) {
        return Some(chosen.clone());
    }
    addresses.iter().find_map(|address| {
        let there: Vec<_> = accounts.iter().filter(|account| is_of(&account.id, address)).collect();
        let owner = address.repository().into_iter().next().unwrap_or_default();
        let own = there.iter().find(|account| account.login.eq_ignore_ascii_case(&owner)).copied();
        Some(own.or_else(|| there.first().copied())?.id.clone())
    })
}

/// The account whose sign-in git gets for these addresses. A chosen one is kept away from a server that is not its own.
pub(crate) fn account_at(chosen: Option<&AccountId>, addresses: &[RemoteAddress], accounts: &[Account]) -> Option<AccountId> {
    account_for(chosen.filter(|chosen| addresses.iter().any(|address| is_of(chosen, address))), addresses, accounts)
}

/// What the branch that is checked out is called at this remote: a service knows only that name. Its own name if it was never sent, or follows one at a remote
/// that is gone.
pub(crate) fn name_at_remote(status: &Status, remote: Option<&RemoteName>) -> Option<BranchName> {
    let branch = status.head.branch()?;
    let followed = status.upstream.as_ref().filter(|upstream| Some(&upstream.remote) == remote);
    Some(followed.map_or(branch, |upstream| &upstream.branch).clone())
}

/// The name under which a fork remembers where it came from. None if a remote leads there already. An `upstream` of the user's that leads somewhere else
/// stays as it is, and this one gets a number.
fn name_for_origin(remotes: &[Remote], of_fork: &RemoteName, came_from: &RemoteAddress) -> Result<Option<RemoteName>, Failure> {
    let leads_there = |remote: &Remote| remote.fetch.as_ref().is_some_and(|address| address.same_repository(came_from));
    if remotes.iter().any(|remote| remote.name != *of_fork && leads_there(remote)) {
        return Ok(None);
    }
    let names = std::iter::once("upstream".to_owned()).chain((2..).map(|number| format!("upstream-{number}")));
    let is_taken = |name: &RemoteName| remotes.iter().any(|remote| remote.name == *name);
    let free = names.map(RemoteName::new).find(|name| !name.as_ref().is_ok_and(is_taken));
    free.transpose().map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))
}

fn is_of(account: &AccountId, address: &RemoteAddress) -> bool {
    match address.transport() {
        Transport::Https => account.host.owns(address),
        Transport::Ssh => address.host() == Some(account.host.name()),
        Transport::Http | Transport::Local => false,
    }
}

impl SigningIn {
    /// The address for the system's browser. It belongs to this sign-in alone.
    #[must_use]
    pub fn address(&self) -> String {
        self.sign_in.address().to_string()
    }

    /// The code the user confirms in the browser, where there is one, and the server beside which alone it may be shown.
    #[must_use]
    pub fn code(&self) -> Option<(String, String)> {
        self.sign_in.code().map(|code| (code.text.to_owned(), code.server.to_string()))
    }

    /// Stops it, while [`SigningIn::finish`] waits: "Cancel".
    #[must_use]
    pub fn stopper(&self) -> Stop {
        self.sign_in.stopper()
    }

    /// Waits for the user and keeps the sign-in. [`Kept::UntilExit`] has to be told: there is no credential store, so it lasts until the app closes.
    ///
    /// # Errors
    /// `Cancelled`, `SignIn` if the user refused or took too long, `Offline`…; the sentence is in the details.
    pub async fn finish(self) -> Result<(Account, Kept), Failure> {
        let Self { core, server, sign_in } = self;
        let failure = |error: AuthError| error.failure(server.host());
        let signed_in = sign_in.finish().await.map_err(failure)?;
        let account = signed_in.account().clone();
        let kept = core.accounts.add(signed_in).await.map_err(failure)?;
        lock(&core.services).remove(&account.id);
        core.parts.store.change_state(|state| state.put_account(account.clone()));
        (core.parts.tell)(Event::Accounts);
        Ok((account, kept))
    }
}

impl Core {
    /// Who is signed in.
    #[must_use]
    pub fn accounts(&self) -> Vec<Account> {
        self.0.parts.store.state().accounts().iter().map(|saved| saved.account.clone()).collect()
    }

    /// Begins a sign-in. Without a `client` it is the app's own registration, which only the public services have; an own server's form gives one.
    ///
    /// # Errors
    /// What went wrong; the sentence is in the details. One sign-in at a time waits for the browser.
    pub async fn sign_in(&self, server: Server, client: Option<Client>) -> Result<SigningIn, Failure> {
        let failure = |error: AuthError| error.failure(server.host());
        let client = client.map_or_else(|| Client::built_in(&server), Ok).map_err(failure)?;
        let sign_in = SignIn::start(&self.0.parts.web, &server, &client).await.map_err(failure)?;
        Ok(SigningIn { core: Arc::clone(&self.0), server, sign_in })
    }

    /// Begins it again for an account whose sign-in counts no longer, with the registration it had.
    ///
    /// # Errors
    /// As in [`Core::sign_in`].
    pub async fn sign_in_again(&self, account: &AccountId) -> Result<SigningIn, Failure> {
        let failure = |error: AuthError| error.failure(&account.host);
        let server = Server::public(account.service).filter(|server| *server.host() == account.host);
        let server = server.map_or_else(|| Server::own(account.service, account.host.clone()), Ok).map_err(failure)?;
        let client = self.0.accounts.client(account).await.ok();
        self.sign_in(server, client).await
    }

    /// Signs out: the tokens here go, and at the service where it has a way for that. Otherwise [`Core::permissions_page`] is offered, asked for before.
    ///
    /// # Errors
    /// If the credential store did not delete them; the account stays in the list then, so that it can be tried again.
    pub async fn sign_out(&self, account: &AccountId) -> Result<Revoked, Failure> {
        // What is kept of its answers goes once no service of it is there any more.
        lock(&self.0.services).remove(account);
        for repo in lock(&self.0.repos).values() {
            let mut at = lock(&repo.0.at);
            if at.as_ref().is_some_and(|at| at.account == *account) {
                *at = None;
            }
            drop(at);
            lock(&repo.0.rules).forget();
        }
        self.0.parts.network.forget(account);
        lock(&self.0.faces).forget(account);
        let revoked = self.0.accounts.sign_out(account).await.map_err(|error| error.failure(&account.host))?;
        self.0.parts.store.change_state(|state| state.remove_account(account));
        (self.0.parts.tell)(Event::Accounts);
        Ok(revoked)
    }

    /// The page where the user takes the app's access back.
    ///
    /// # Errors
    /// If nobody like this is signed in.
    pub fn permissions_page(&self, account: &AccountId) -> Result<String, Failure> {
        Ok(self.0.service(account)?.permissions_page())
    }

    /// Where the user lets Asya for Git see the repositories of an organisation, or asks its owners for it. None where nothing is hidden for want
    /// of that, or if nobody like this is signed in.
    #[must_use]
    pub fn groups_page(&self, account: &AccountId) -> Option<String> {
        let client = Client::built_in(&Server::public(account.service)?).ok()?;
        self.0.service(account).ok()?.groups_page(client.id())
    }

    /// What the service of an account can do, and its words for things.
    ///
    /// # Errors
    /// If nobody like this is signed in.
    pub fn abilities(&self, account: &AccountId) -> Result<(Capabilities, Words), Failure> {
        let service = self.0.service(account)?;
        Ok((service.capabilities().clone(), service.words()))
    }

    /// The repositories of an account, page by page, for the dialog that clones. [`Page::left_out`] has to be told.
    ///
    /// # Errors
    /// What the service says.
    pub async fn repositories_of(&self, account: &AccountId, after: Option<&Mark>) -> Result<Page<RemoteRepository>, Failure> {
        let service = self.0.service(account)?;
        self.0.told(account, service.repositories(after)).await
    }

    /// Under whom a repository can be put.
    ///
    /// # Errors
    /// What the service says.
    pub async fn owners(&self, account: &AccountId) -> Result<Vec<Owner>, Failure> {
        let service = self.0.service(account)?;
        self.0.told(account, service.owners()).await
    }

    /// Why a repository of the list has no page at a service. None if it can have one. It need not be open for this, and nobody is asked.
    #[must_use]
    pub fn why_no_page(&self, id: RepositoryId) -> Option<&'static str> {
        self.seen_by(id).err()
    }

    /// Its page at its service. None if the service has none.
    ///
    /// # Errors
    /// What the service says; `NotFound` with the sentence of [`Core::why_no_page`] if there is one.
    pub async fn page_of(&self, id: RepositoryId) -> Result<Option<String>, Failure> {
        let (address, account) = self.seen_by(id).map_err(|why| Failure::with_details(FailureKind::NotFound, why))?;
        let service = self.0.service(&account)?;
        let repository = self.0.told(&account, service.repository(&address)).await?;
        Ok(service.page(&repository, Place::Repository))
    }

    /// Where a repository of the list is, and the account that is asked about it.
    fn seen_by(&self, id: RepositoryId) -> Result<(RemoteAddress, AccountId), &'static str> {
        let saved = self.0.saved(id).ok();
        let chosen = saved.as_ref().and_then(|saved| saved.account.as_ref()).map(|choice| choice.id.clone());
        let address = saved.and_then(|saved| saved.remote).filter(|address| address.transport() != Transport::Local);
        let address = address.ok_or(AtService::NOWHERE)?;
        let account = account_for(chosen.as_ref(), std::slice::from_ref(&address), &self.accounts()).ok_or(AtService::SIGNED_OUT)?;
        Ok((address, account))
    }

    /// A picture of a person at the service's own servers.
    ///
    /// # Errors
    /// What the service says; any other address is refused.
    pub async fn picture(&self, account: &AccountId, address: &str) -> Result<Picture, Failure> {
        let service = self.0.service(account)?;
        service.picture(address).await
    }
}

impl Inner {
    fn service(&self, account: &AccountId) -> Result<Arc<dyn Service>, Failure> {
        if let Some(service) = lock(&self.services).get(account) {
            return Ok(Arc::clone(service));
        }
        let state = self.parts.store.state();
        let saved = state.accounts().iter().find(|saved| saved.account.id == *account);
        let saved = saved.ok_or_else(|| Failure::new(FailureKind::SignIn(account.host.name().to_owned())))?;
        let service = connect(&self.parts.network, &self.accounts, &saved.account)?;
        Ok(Arc::clone(lock(&self.services).entry(account.clone()).or_insert(service)))
    }

    /// Hands an answer on, and tells if the sign-in counts no longer.
    async fn told<T>(&self, account: &AccountId, answer: impl Future<Output = Result<T, Failure>>) -> Result<T, Failure> {
        let answer = answer.await;
        if matches!(&answer, Err(failure) if matches!(failure.kind, FailureKind::SignIn(_))) {
            (self.parts.tell)(Event::SignInAgain(account.clone()));
        }
        answer
    }
}

/// What is known of where a repository comes from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ForkedFrom {
    /// Its service was not asked yet or did not answer. This is no "no".
    NotKnown,
    /// The service names none. One that this account may not see is not named either.
    Nothing,
    /// It is a fork of this one, as `owner/name`.
    Repository(String),
}

impl Repo {
    /// The account this repository uses.
    #[must_use]
    pub fn account(&self) -> Option<AccountId> {
        self.account_of(&self.remotes())
    }

    /// Chooses the account it uses; none lets the address decide again.
    pub fn use_account(&self, account: Option<AccountId>) {
        self.0.core.change_saved(self.0.id, |saved| saved.account = account.map(Into::into));
        self.tell(Event::Changed(self.0.id, Part::Service));
    }

    /// What the user has this fork for, if they chose.
    #[must_use]
    pub fn fork_use(&self) -> Option<ForkUse> {
        self.0.core.parts.store.state().repository(self.0.id)?.fork_use()
    }

    /// Remembers what the user has this fork for.
    pub fn set_fork_use(&self, choice: ForkUse) {
        self.0.core.change_saved(self.0.id, |saved| saved.set_fork_use(Some(choice)));
    }

    /// The repository at its service. It is asked once for each address and account.
    async fn at(&self) -> Result<At, Failure> {
        let address = self.remote().and_then(|remote| remote.fetch).ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let host = address.host().unwrap_or_default().to_owned();
        let account = self.account().ok_or_else(|| Failure::new(FailureKind::SignIn(host)))?;
        if let Some(at) = self.known_at(&address, &account) {
            return Ok(at);
        }
        let service = self.0.core.service(&account)?;
        let repository = self.0.core.told(&account, service.repository(&address)).await?;
        let at = At { address, account, service, repository };
        *lock(&self.0.at) = Some(at.clone());
        // What is possible and where it was forked from is known from now on.
        self.tell(Event::Changed(self.0.id, Part::Service));
        Ok(at)
    }

    fn known_at(&self, address: &RemoteAddress, account: &AccountId) -> Option<At> {
        lock(&self.0.at).clone().filter(|at| at.address == *address && at.account == *account)
    }

    /// Whether it is a fork, from what its service has told already. Nobody is asked for it: [`Repo::at_service`] does that, and [`Part::Service`] says when it is known.
    #[must_use]
    pub fn forked_from(&self) -> ForkedFrom {
        let address = self.remote().and_then(|remote| remote.fetch);
        let at = address.zip(self.account()).and_then(|(address, account)| self.known_at(&address, &account));
        match at {
            None => ForkedFrom::NotKnown,
            Some(at) => at.repository.parent.map_or(ForkedFrom::Nothing, ForkedFrom::Repository),
        }
    }

    /// What the service of the remote can do. Nobody is asked for it.
    pub(crate) fn service_of_remote(&self) -> AtService {
        let address = self.remote().and_then(|remote| remote.fetch).filter(|address| address.transport() != Transport::Local);
        let Some(address) = address else { return AtService::Nowhere };
        let Some(account) = self.account() else { return AtService::SignedOut };
        let Ok(service) = self.0.core.service(&account) else { return AtService::SignedOut };
        let is_fork = self.known_at(&address, &account).is_some_and(|at| at.repository.parent.is_some());
        AtService::Here { capabilities: service.capabilities().clone(), is_fork }
    }

    /// The picture of a commit's author at the service, by the commit: none if the service knows nobody for the address in it, or has the picture at somebody
    /// else's server. It is asked once for each address; what fails is asked again the next time.
    ///
    /// # Errors
    /// As in [`Repo::at_service`]. Then the letters of the name stand there.
    pub async fn author_picture(&self, commit: &Commit) -> Result<Option<Picture>, Failure> {
        let at = self.at().await?;
        let email = commit.author.person.email.to_lowercase();
        if email.is_empty() {
            return Ok(None);
        }
        // The user's own commits are mostly looked at before they are at the service.
        let own = self.0.core.parts.store.state().accounts().iter().find(|saved| saved.account.id == at.account).and_then(|saved| {
            let is_own = saved.account.emails.iter().any(|known| known.to_lowercase() == email);
            saved.account.avatar.clone().filter(|_| is_own)
        });
        let key = (at.account.clone(), email);
        let cell = lock(&self.0.core.faces).of(key);
        let asked = cell.get_or_try_init(|| async {
            let address = match own {
                Some(own) => Some(own),
                None => self.0.core.told(&at.account, at.service.author_picture(&at.repository, &commit.id)).await?,
            };
            match address {
                Some(address) => at.service.picture(&address).await.map(Some),
                None => Ok(None),
            }
        });
        asked.await.cloned()
    }

    /// The service, if it was asked already.
    pub(crate) fn known_service(&self) -> Option<Arc<dyn Service>> {
        lock(&self.0.at).as_ref().map(|at| Arc::clone(&at.service))
    }

    /// What its service tells of it: who sees it, what it was forked from, whether it was put to rest.
    ///
    /// # Errors
    /// `SignIn` if nobody is signed in there, `NotFound` without a remote; what the service says.
    pub async fn at_service(&self) -> Result<RemoteRepository, Failure> {
        Ok(self.at().await?.repository)
    }

    /// The open pull requests, page by page. [`Page::left_out`] has to be told.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn pull_requests(&self, after: Option<&Mark>) -> Result<Page<PullRequest>, Failure> {
        let at = self.at().await?;
        self.0.core.told(&at.account, at.service.pull_requests(&at.repository, None, after)).await
    }

    /// The open pull request of the branch that is checked out. One of a fork's branch with the same name is not it, unless it stands at our commit.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn pull_request_here(&self) -> Result<Option<PullRequest>, Failure> {
        let Some(status) = self.status() else { return Ok(None) };
        let Some(name) = self.branch_at_remote() else { return Ok(None) };
        let at = self.at().await?;
        let mut mark = None;
        loop {
            let asked = at.service.pull_requests(&at.repository, Some(&name), mark.as_ref());
            let page = self.0.core.told(&at.account, asked).await?;
            let is_ours = |request: &PullRequest| !request.from_fork || Some(&request.head) == status.head.commit();
            if let Some(found) = page.items.into_iter().find(is_ours) {
                return Ok(Some(found));
            }
            match page.next {
                Some(next) => mark = Some(next),
                None => return Ok(None),
            }
        }
    }

    /// What [`Command::CheckOutPullRequest`] takes for this one.
    ///
    /// # Errors
    /// `NotFound` if its fork is gone and the service keeps no copy.
    pub async fn branch_of(&self, request: &PullRequest) -> Result<PullBranch, Failure> {
        let at = self.at().await?;
        let missing = || Failure::new(FailureKind::NotFound);
        let remote = self.remote().ok_or_else(missing)?.name;
        if !request.from_fork {
            return Ok(PullBranch { remote, address: None, source: request.from.to_ref(), name: request.from.clone() });
        }
        // Not under the name it has in the fork: that is often `main`.
        let name = BranchName::new(format!("pr/{}", request.number)).map_err(|_| missing())?;
        match at.service.source(&at.repository, request).ok_or_else(missing)? {
            Source::Ref(source) => Ok(PullBranch { remote, address: None, source, name }),
            Source::Branch(address, branch) => {
                let known = self.remotes().into_iter().find(|remote| remote.fetch.as_ref() == Some(&address));
                let (remote, address) = match known {
                    Some(remote) => (remote.name, None),
                    None => (RemoteName::new(format!("pr-{}", request.number)).map_err(|_| missing())?, Some(address)),
                };
                Ok(PullBranch { remote, address, source: branch.to_ref(), name })
            }
        }
    }

    /// The checks of a commit. With [`Checks::is_partial`] nobody may say that everything passed.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn checks(&self, commit: &ObjectId) -> Result<Checks, Failure> {
        let at = self.at().await?;
        let mut checks = self.0.core.told(&at.account, at.service.checks(&at.repository, commit)).await?;
        lock(&self.0.reruns).correct(commit, &mut checks.all, Instant::now());
        Ok(checks)
    }

    /// Runs a check again.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn run_again(&self, check: &Check) -> Result<(), Failure> {
        let at = self.at().await?;
        self.0.core.told(&at.account, at.service.run_again(&at.repository, check)).await?;
        lock(&self.0.reruns).begins(check, Instant::now());
        self.tell(Event::Changed(self.0.id, Part::Service));
        Ok(())
    }

    /// What was said at a pull request since a time.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn talk(&self, number: u64, since: SystemTime) -> Result<Talk, Failure> {
        let at = self.at().await?;
        self.0.core.told(&at.account, at.service.talk(&at.repository, number, since)).await
    }

    /// What the service asks of those who push to this branch: [`Repo::rules`] keeps it.
    pub(crate) async fn rules_at_service(&self, branch: &BranchName) -> Result<Rules, Failure> {
        let at = self.at().await?;
        self.0.core.told(&at.account, at.service.rules(&at.repository, branch)).await
    }

    /// Issues for `#` in a message. Not all of them.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn issues(&self, words: &str) -> Result<Vec<Issue>, Failure> {
        let at = self.at().await?;
        self.0.core.told(&at.account, at.service.issues(&at.repository, words)).await
    }

    /// People for `@` in a message and for co-authors. Not all of them.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn people(&self, words: &str) -> Result<Vec<Mention>, Failure> {
        let at = self.at().await?;
        self.0.core.told(&at.account, at.service.people(&at.repository, words)).await
    }

    /// The address of a page at the service. None if it has no such page.
    ///
    /// # Errors
    /// As in [`Repo::at_service`].
    pub async fn page(&self, place: Place<'_>) -> Result<Option<String>, Failure> {
        let at = self.at().await?;
        Ok(at.service.page(&at.repository, place))
    }

    /// The page where the user finishes a pull request of the branch that is checked out.
    ///
    /// # Errors
    /// As in [`Repo::at_service`]; `NotFound` without a branch.
    pub async fn new_pull_request_page(&self, into: &BranchName) -> Result<String, Failure> {
        let at = self.at().await?;
        let from = self.branch_at_remote().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        Ok(at.service.new_pull_request_page(&at.repository, &NewPullRequest { into: into.clone(), from, from_fork: None }))
    }

    /// Publishes the repository: makes it at the service, adds it as `origin` and sends the branch. If sending fails, the repository is there and the
    /// button says "Publish branch" from then on.
    ///
    /// # Errors
    /// `Exists` if there is an `origin` already or the service has one of this name; what the service and `git` say.
    pub async fn publish(&self, publish: Publish, stop: CancellationToken) -> Result<Outcome, Failure> {
        let origin = RemoteName::origin();
        if self.remotes().iter().any(|remote| remote.name == origin) {
            return Err(Failure::new(FailureKind::Exists(origin.to_string())));
        }
        let service = self.0.core.service(&publish.account)?;
        let made = tokio::select! {
            // Whether the service made it then, nobody knows here; a second try says that it exists.
            () = stop.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
            made = self.0.core.told(&publish.account, service.create(&publish.new)) => made?,
        };
        let address = if publish.over_ssh { made.ssh.clone().unwrap_or(made.https) } else { made.https };
        // From here on it is noted in any case: a repository at the service that nothing here knows of would only confuse.
        self.run(Command::AddRemote(origin.clone(), address), CancellationToken::new()).await?;
        self.use_account(Some(publish.account));
        if self.status().is_some_and(|status| status.head.commit().is_none()) {
            return Ok(Outcome::Done(crate::Done {
                words: "Published the repository. It has no commit yet.".into(),
                ..crate::Done::default()
            }));
        }
        let branch = self.branch().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        self.run(Command::Publish(origin, branch), stop).await
    }

    /// Makes a fork and goes on there: `origin` leads to it then, and `upstream` to where it came from, or `upstream-2` if the user has another `upstream`.
    ///
    /// # Errors
    /// What the service and `git` say. Nothing here was changed if the fork was not made.
    pub async fn fork(&self, to: Option<&Owner>, stop: CancellationToken) -> Result<RemoteRepository, Failure> {
        let at = self.at().await?;
        let remote = self.remote().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let fork = tokio::select! {
            () = stop.cancelled() => return Err(Failure::new(FailureKind::Cancelled)),
            fork = self.0.core.told(&at.account, at.service.fork(&at.repository, to)) => fork?,
        };
        let address = match at.address.transport() {
            Transport::Ssh => fork.ssh.clone().unwrap_or_else(|| fork.https.clone()),
            _ => fork.https.clone(),
        };
        if let Some(upstream) = name_for_origin(&self.remotes(), &remote.name, &at.address)? {
            self.run(Command::AddRemote(upstream, at.address.clone()), CancellationToken::new()).await?;
        }
        self.run(Command::ChangeRemote(remote.name, address), CancellationToken::new()).await?;
        Ok(fork)
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{Head, Host, ServiceKind, Upstream};

    use super::*;

    fn account(service: ServiceKind, host: &str, login: &str) -> Account {
        Account {
            id: AccountId { service, host: Host::parse(host).unwrap(), user: login.to_owned() },
            login: login.to_owned(),
            name: login.to_owned(),
            emails: Vec::new(),
            avatar: None,
        }
    }

    fn chosen(chosen: Option<&AccountId>, address: &str) -> Option<String> {
        let accounts = [
            account(ServiceKind::GitHub, "github.com", "mara"),
            account(ServiceKind::GitHub, "github.com", "Harbour"),
            account(ServiceKind::GitLab, "git.example/gitlab", "mara"),
        ];
        account_for(chosen, &[RemoteAddress::parse(address).unwrap()], &accounts).map(|id| format!("{} {}", id.host, id.user))
    }

    #[test]
    fn the_account_is_one_of_the_same_server() {
        assert_eq!(chosen(None, "https://github.com/harbour/lamp.git").as_deref(), Some("github.com Harbour"));
        assert_eq!(chosen(None, "git@github.com:somebody/lamp.git").as_deref(), Some("github.com mara"));
        assert_eq!(chosen(None, "https://git.example/gitlab/a/b").as_deref(), Some("git.example/gitlab mara"));
        for other in [
            "https://git.example/other/b",
            "https://github.com:8443/a/b",
            "http://github.com/a/b",
            "https://github.com.evil.example/a/b",
            "/a/b",
        ] {
            assert_eq!(chosen(None, other), None, "{other}");
        }
    }

    #[test]
    fn the_users_choice_counts_while_it_is_signed_in() {
        let mara = account(ServiceKind::GitHub, "github.com", "mara").id;
        assert_eq!(chosen(Some(&mara), "https://github.com/harbour/lamp").as_deref(), Some("github.com mara"));
        let gone = account(ServiceKind::GitHub, "github.com", "gone").id;
        assert_eq!(chosen(Some(&gone), "https://github.com/harbour/lamp").as_deref(), Some("github.com Harbour"));
    }

    #[test]
    fn a_chosen_account_is_kept_away_from_other_servers() {
        let accounts = [account(ServiceKind::GitHub, "github.com", "mara"), account(ServiceKind::GitLab, "gitlab.com", "mara")];
        let at = |addresses: &[&str]| {
            let addresses: Vec<_> = addresses.iter().map(|address| RemoteAddress::parse(address).unwrap()).collect();
            account_at(Some(&accounts[0].id), &addresses, &accounts).map(|id| id.host.to_string())
        };
        assert_eq!(at(&["https://github.com/a/b"]).as_deref(), Some("github.com"));
        assert_eq!(at(&["https://gitlab.com/a/b"]).as_deref(), Some("gitlab.com"));
        assert_eq!(at(&["https://other.example/a/b"]), None);
    }

    #[test]
    fn a_service_hears_the_name_the_branch_has_there() {
        let name = |text: &str| BranchName::new(text).unwrap();
        let commit = ObjectId::parse(&"a".repeat(40)).unwrap();
        let mut status = Status {
            head: Head::Branch(name("lamp"), commit.clone()),
            upstream: None,
            changes: Vec::new(),
            cut_off: None,
            operation: None,
        };
        let origin = RemoteName::origin();
        let there = |status: &Status| name_at_remote(status, Some(&origin));
        assert_eq!(there(&status), Some(name("lamp")));
        status.upstream = Some(Upstream { remote: RemoteName::origin(), branch: name("sam/lamp"), exists: true, ahead: 0, behind: 0 });
        assert_eq!(there(&status), Some(name("sam/lamp")));
        assert_eq!(name_at_remote(&status, Some(&RemoteName::new("other").unwrap())), Some(name("lamp")), "it is called so elsewhere");
        status.head = Head::Detached(commit);
        assert_eq!(there(&status), None);
    }

    #[test]
    fn an_upstream_of_the_users_own_stays() {
        let remote = |name: &str, address: &str| Remote {
            name: RemoteName::new(name).unwrap(),
            fetch: Some(RemoteAddress::parse(address).unwrap()),
            push: None,
        };
        let origin = remote("origin", "https://github.com/harbour/lamp.git");
        let came_from = origin.fetch.clone().unwrap();
        let name = |more: &[Remote]| {
            let all: Vec<_> = std::iter::once(&origin).chain(more).cloned().collect();
            name_for_origin(&all, &origin.name, &came_from).unwrap().map(|name| name.to_string())
        };
        assert_eq!(name(&[]).as_deref(), Some("upstream"));
        assert_eq!(name(&[remote("upstream", "https://github.com/other/lamp")]).as_deref(), Some("upstream-2"));
        // It is the same repository, however it is written and whatever it is called.
        assert_eq!(name(&[remote("harbour", "git@github.com:harbour/lamp.git")]), None);
    }
}
