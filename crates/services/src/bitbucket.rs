//! Bitbucket Cloud.
//!
//! | Call | Read at developer.atlassian.com/cloud/bitbucket/rest, 2026-12-31 |
//! | --- | --- |
//! | repositories, making one, forks | api-group-repositories |
//! | workspaces, people | api-group-workspaces |
//! | pull requests, reviews and comments | api-group-pullrequests |
//! | checks | api-group-commit-statuses, api-group-pipelines |
//! | rules | api-group-branch-restrictions, api-group-branching-model |
//!
//! The issue tracker and the list of all repositories left the API in 2026 (developer.atlassian.com/cloud/bitbucket/changelog), so there are no
//! issues, and repositories are listed for each workspace. There is no GraphQL and no ref for a pull request.

mod checks;
mod pulls;
mod rules;

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, SystemTime},
};

use asya_for_git_model::{
    AccountId, BranchName, Capabilities, Capability, Check, Failure, FailureKind, Issue, Mention, NewPullRequest, NewRepository, ObjectId,
    Owner, OwnerKind, PullRequest, RemoteAddress, RemoteRepository, Rules, Visibility,
};
use futures_util::future::ready;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use url::Url;

use crate::{
    Answer, Checks, Mark, Page, Picture, Place, Service, Source, Talk,
    api::{Api, Ask, Refusal, if_told, until_ready, when_made},
    links::{encoded, own},
    page::{Place as Next, Pushable, Writable},
    picture,
    reading::{Each, Whole, branch, found, https_address, unexpected},
};

pub(crate) struct Bitbucket {
    api: Api,
    capabilities: Capabilities,
    /// Whole names of commits by their short ones, as the lists of pull requests have only those.
    whole: Mutex<HashMap<String, ObjectId>>,
}

/// A page of a list.
#[derive(Deserialize)]
#[serde(bound = "T: DeserializeOwned")]
struct Paged<T> {
    #[serde(default)]
    values: Each<T>,
    next: Option<String>,
    /// How many there are on all pages. Not every list says so.
    size: Option<u64>,
}

#[derive(Deserialize)]
struct Repository {
    full_name: String,
    description: Option<String>,
    is_private: Option<bool>,
    parent: Option<Parent>,
    mainbranch: Option<Named>,
    links: Option<Links>,
    enforced_signed_commits: Option<bool>,
}

#[derive(Deserialize)]
struct Parent {
    full_name: String,
}

#[derive(Deserialize)]
struct Named {
    name: Option<String>,
}

/// The links of anything.
#[derive(Deserialize, Default)]
#[serde(default)]
struct Links {
    html: Option<Link>,
    avatar: Option<Link>,
    clone: Each<CloneLink>,
}

#[derive(Deserialize)]
struct Link {
    href: Option<String>,
}

#[derive(Deserialize)]
struct CloneLink {
    name: String,
    href: String,
}

impl Links {
    fn page(&self) -> Option<&str> {
        self.html.as_ref()?.href.as_deref()
    }

    fn clone_address(&self, name: &str) -> Option<&str> {
        self.clone.0.iter().find(|link| link.name == name).map(|link| link.href.as_str())
    }
}

#[derive(Deserialize)]
struct User {
    uuid: Option<String>,
    nickname: Option<String>,
    display_name: Option<String>,
    links: Option<Links>,
}

impl User {
    fn picture(&self) -> Option<&str> {
        self.links.as_ref()?.avatar.as_ref()?.href.as_deref()
    }
}

/// The name in mentions; teams and apps have only the other one.
fn login(user: Option<&User>) -> String {
    let name = user.and_then(|user| user.nickname.as_deref().or(user.display_name.as_deref()));
    name.filter(|name| !name.is_empty()).unwrap_or("Former user").to_owned()
}

#[derive(Deserialize)]
struct Access {
    #[serde(default)]
    administrator: bool,
    workspace: Workspace,
}

#[derive(Deserialize)]
struct Workspace {
    slug: String,
}

impl Bitbucket {
    pub(crate) fn new(api: Api) -> Self {
        use Capability as C;
        let capabilities = Capabilities::new([
            C::CreateRepository,
            C::Fork,
            C::PullRequests,
            C::Drafts,
            C::Checks,
            C::RunChecksAgain,
            C::CheckSteps,
            C::BranchRules,
            C::Mentions,
        ]);
        Self { api, capabilities, whole: Mutex::default() }
    }

    async fn paged<T: DeserializeOwned>(&self, ask: Ask) -> Result<(Each<T>, Option<Url>), Refusal> {
        let Paged { values, next, .. } = self.api.json(ask).await?;
        Ok((values, next.map(|next| self.api.next_url(&next)).transpose()?))
    }

    /// A list to its end, or for so many pages.
    async fn all<T: DeserializeOwned>(&self, first: Url, most: usize) -> Result<Whole<T>, Refusal> {
        let mut all = Whole::default();
        let mut at = Some(first);
        for _ in 0..most {
            let Some(url) = at else { return Ok(all) };
            let (items, next) = self.paged(Ask::polled(url)).await?;
            all.add(items);
            at = next;
        }
        all.is_partial |= at.is_some();
        Ok(all)
    }

    /// An address below a repository, whose key is `workspace/slug`.
    fn repo_url(&self, key: &str, rest: &[&str], query: &[(&str, &str)]) -> Result<Url, Failure> {
        let (workspace, slug) = found(key.split_once('/'))?;
        let path: Vec<&str> = ["repositories", workspace, slug].into_iter().chain(rest.iter().copied()).collect();
        Ok(self.api.url(&path, query))
    }

    fn page_of(&self, key: &str, rest: &str) -> String {
        format!("{}/{}{rest}", self.api.web(), encoded(key.as_bytes(), true))
    }

    fn read_repository(&self, repository: Repository, writable: Option<&Pushable>) -> Option<RemoteRepository> {
        let host = &self.api.account.id.host;
        let (owner, name) = repository.full_name.split_once('/')?;
        let links = repository.links.unwrap_or_default();
        Some(RemoteRepository {
            owner: owner.to_owned(),
            name: name.to_owned(),
            description: repository.description.unwrap_or_default(),
            visibility: if repository.is_private == Some(false) { Visibility::Public } else { Visibility::Private },
            default_branch: branch(repository.mainbranch.and_then(|branch| branch.name).as_deref()),
            https: https_address(host, plain(links.clone_address("https")).as_deref(), &format!("{}.git", repository.full_name))?,
            // Whether it is empty is not in the answer, and what `mainbranch` is then is not documented.
            is_empty: None,
            ssh: self.api.ssh(links.clone_address("ssh")),
            page: own(host, links.page()).unwrap_or_else(|| self.page_of(&repository.full_name, "")),
            parent: repository.parent.map(|parent| parent.full_name),
            can_push: writable.and_then(|all| all.has(&repository.full_name)),
            archived: false,
            key: repository.full_name,
        })
    }

    async fn workspaces(&self) -> Result<Vec<Access>, Failure> {
        Ok(self.all(self.api.url(&["user", "workspaces"], &[("pagelen", "100")]), 10).await?.items)
    }

    /// The repositories of a workspace this account may push to. A repository itself doesn't say it. `only` asks for one of them.
    async fn writable(&self, workspace: &str, only: Option<&str>) -> Result<Writable, Failure> {
        let filter = only.map(|only| format!("full_name = {}", quoted(only)));
        let mut query = vec![("role", "contributor"), ("pagelen", "100"), ("fields", "values.full_name,next")];
        query.extend(filter.as_deref().map(|filter| ("q", filter)));
        let names = if_told(self.all::<Parent>(self.api.url(&["repositories", workspace], &query), 10).await)?;
        // A refusal says nothing of who may push.
        let is_whole = names.as_ref().is_some_and(|names| !names.is_partial);
        let keys = names.unwrap_or_default().items.into_iter().map(|it| it.full_name).collect();
        Ok(Some(Arc::new(Pushable { keys, is_whole })))
    }

    async fn list(&self, after: Option<&Mark>) -> Result<Page<RemoteRepository>, Failure> {
        let (mut left, at, writable) = match after {
            Some(Mark(Next::Workspaces { left, at, writable })) => (left.clone(), at.clone(), writable.clone()),
            _ => (self.workspaces().await?.into_iter().map(|access| access.workspace.slug).collect(), None, None),
        };
        let Some(workspace) = left.first().cloned() else { return Ok(Page::last(Vec::new())) };
        let writable = if writable.is_some() { writable } else { self.writable(&workspace, None).await? };
        let first = || self.api.url(&["repositories", &workspace], &[("role", "member"), ("pagelen", "100"), ("sort", "-updated_on")]);
        // A workspace may ask for a second step or an address of its own at the sign-in. The others are shown all the same.
        let (items, next) = if_told(self.paged::<Repository>(Ask::polled(at.unwrap_or_else(first))).await)?.unwrap_or_default();
        let mut page = Page::of(items, |repository| self.read_repository(repository, writable.as_deref()), None);
        page.next = if next.is_some() {
            Some(Mark(Next::Workspaces { left, at: next, writable }))
        } else {
            left.remove(0);
            (!left.is_empty()).then(|| Mark(Next::Workspaces { left, at: None, writable: None }))
        };
        Ok(page)
    }

    async fn one(&self, key: &str) -> Result<Repository, Failure> {
        Ok(self.api.json(Ask::get(self.repo_url(key, &[], &[])?)).await?)
    }

    async fn find(&self, key: &str) -> Result<RemoteRepository, Failure> {
        let repository = self.one(key).await?;
        let (workspace, _) = found(repository.full_name.split_once('/'))?;
        let writable = self.writable(workspace, Some(&repository.full_name)).await?;
        let found = self.read_repository(repository, writable.as_deref()).ok_or_else(|| unexpected("the repository has no name"))?;
        let is_empty = self.is_empty(&found.key).await?;
        Ok(RemoteRepository { default_branch: found.default_branch.filter(|_| is_empty != Some(true)), is_empty, ..found })
    }

    /// Whether a repository has neither a branch nor a tag. None if that isn't told.
    async fn is_empty(&self, key: &str) -> Result<Option<bool>, Failure> {
        let url = self.repo_url(key, &["refs"], &[("pagelen", "1"), ("fields", "values.name")])?;
        Ok(if_told(self.paged::<Named>(Ask::get(url)).await)?.map(|(Each(refs, lost), _)| refs.is_empty() && lost == 0))
    }

    async fn find_owners(&self) -> Result<Vec<Owner>, Failure> {
        let login = &self.api.account.login;
        let mut all: Vec<Owner> = self
            .workspaces()
            .await?
            .into_iter()
            .map(|Access { workspace: Workspace { slug }, .. }| Owner {
                // Everybody had a workspace of their own name once. For newer accounts all are alike.
                kind: if slug.eq_ignore_ascii_case(login) { OwnerKind::User } else { OwnerKind::Group },
                name: slug.clone(),
                key: slug,
                is_public: false,
            })
            .collect();
        all.sort_by_key(|owner| owner.kind != OwnerKind::User);
        Ok(all)
    }

    async fn make(&self, new: &NewRepository) -> Result<RemoteRepository, Failure> {
        let slug = slug(&new.name);
        if slug.is_empty() {
            return Err(Failure::new(FailureKind::RefusedByRule("The name needs a letter or a digit.".to_owned())));
        }
        let body = json!({
            "scm": "git",
            "name": new.name,
            "description": new.description,
            "is_private": new.visibility != Visibility::Public,
        });
        let ask = Ask::post(self.api.url(&["repositories", &new.owner, &slug], &[]), &body);
        let made: Repository = self.api.json(ask).await.map_err(|refusal| when_made(refusal, &new.name))?;
        self.made(made).map(|made| RemoteRepository { default_branch: None, is_empty: Some(true), ..made })
    }

    /// Who made a repository may push to it.
    fn made(&self, repository: Repository) -> Result<RemoteRepository, Failure> {
        let made = self.read_repository(repository, None).ok_or_else(|| unexpected("the new repository has no name"))?;
        Ok(RemoteRepository { can_push: Some(true), ..made })
    }

    async fn copy(&self, repository: &RemoteRepository, to: Option<&Owner>) -> Result<RemoteRepository, Failure> {
        let workspace = if let Some(to) = to {
            to.key.clone()
        } else {
            let all = self.workspaces().await?;
            let own = all.iter().find(|it| it.workspace.slug.eq_ignore_ascii_case(&self.api.account.login));
            let best = own.or_else(|| all.iter().find(|it| it.administrator)).or_else(|| all.first());
            let none = || Failure::with_details(FailureKind::NoPermission, "This account has no workspace to put the fork in.");
            best.ok_or_else(none)?.workspace.slug.clone()
        };
        let mut body = json!({ "workspace": { "slug": workspace } });
        // "To fork a repository into the same workspace, also specify a new name."
        if workspace == repository.owner {
            body["name"] = json!(format!("{}-fork", repository.name));
        }
        let ask = Ask::post(self.repo_url(&repository.key, &["forks"], &[])?, &body);
        let made: Repository = self.api.json(ask).await.map_err(|refusal| when_made(refusal, &repository.name))?;
        let key = made.full_name;
        let (key, is_empty) = (key.as_str(), repository.is_empty == Some(true) || repository.default_branch.is_none());
        until_ready(self.api.network(), || async move {
            match self.one(key).await {
                Ok(there) if is_empty || there.mainbranch.is_some() => {
                    self.made(there).map(|made| Some(RemoteRepository { is_empty: repository.is_empty, ..made }))
                }
                Ok(_) => Ok(None),
                Err(failure) if failure.kind == FailureKind::NotFound => Ok(None),
                Err(failure) => Err(failure),
            }
        })
        .await
    }

    async fn find_people(&self, repository: &RemoteRepository, words: &str) -> Result<Vec<Mention>, Failure> {
        #[derive(Deserialize)]
        struct Membership {
            user: User,
        }
        let words = words.trim().trim_start_matches('@').to_lowercase();
        // The list can't be searched there.
        let url = self.api.url(&["workspaces", &repository.owner, "members"], &[("pagelen", "100")]);
        let members = if_told(self.all::<Membership>(url, 10).await)?.unwrap_or_default();
        let people = members.items.into_iter().map(|member| Mention {
            login: login(Some(&member.user)),
            avatar: picture::address(&self.api.account, member.user.picture()),
            name: member.user.display_name.filter(|name| !name.is_empty()).or(member.user.nickname).unwrap_or_default(),
            email: None,
        });
        Ok(people.filter(|it| it.login.to_lowercase().contains(&words) || it.name.to_lowercase().contains(&words)).take(50).collect())
    }
}

/// The address without the name of the user, which Bitbucket writes into it.
fn plain(address: Option<&str>) -> Option<String> {
    let mut url = Url::parse(address?).ok()?;
    url.set_username("").ok()?;
    url.set_password(None).ok()?;
    Some(url.into())
}

/// A text in a filter: developer.atlassian.com/cloud/bitbucket/rest/intro, "Filtering".
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}

/// The name of a repository as it stands in addresses.
fn slug(name: &str) -> String {
    let mut slug = String::new();
    for c in name.trim().chars() {
        let c = c.to_ascii_lowercase();
        if c.is_ascii_alphanumeric() || "_-.".contains(c) {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches(['-', '.']);
    if slug.contains(|c: char| c.is_ascii_alphanumeric()) { slug.to_owned() } else { String::new() }
}

impl Service for Bitbucket {
    fn account(&self) -> &AccountId {
        &self.api.account.id
    }

    fn capabilities(&self) -> &Capabilities {
        &self.capabilities
    }

    fn rest(&self) -> Option<Duration> {
        self.api.rest()
    }

    fn knows(&self, address: &RemoteAddress) -> bool {
        // support.atlassian.com/bitbucket-cloud/docs/configure-ssh-and-two-step-verification, "SSH over port 443"
        self.api.knows(address, &["altssh.bitbucket.org"])
    }

    fn repositories<'a>(&'a self, after: Option<&'a Mark>) -> Answer<'a, Page<RemoteRepository>> {
        Box::pin(self.list(after))
    }

    fn owners(&self) -> Answer<'_, Vec<Owner>> {
        Box::pin(self.find_owners())
    }

    fn create<'a>(&'a self, new: &'a NewRepository) -> Answer<'a, RemoteRepository> {
        Box::pin(self.make(new))
    }

    fn repository<'a>(&'a self, address: &'a RemoteAddress) -> Answer<'a, RemoteRepository> {
        Box::pin(async move {
            if !self.knows(address) {
                return Err(Failure::new(FailureKind::NotFound));
            }
            match self.api.parts(address)?.as_slice() {
                [workspace, slug] => self.find(&format!("{workspace}/{slug}")).await,
                _ => Err(Failure::new(FailureKind::NotFound)),
            }
        })
    }

    fn fork<'a>(&'a self, repository: &'a RemoteRepository, to: Option<&'a Owner>) -> Answer<'a, RemoteRepository> {
        Box::pin(self.copy(repository, to))
    }

    fn default_branch<'a>(&'a self, repository: &'a RemoteRepository) -> Answer<'a, Option<BranchName>> {
        Box::pin(async move { Ok(branch(self.one(&repository.key).await?.mainbranch.and_then(|branch| branch.name).as_deref())) })
    }

    fn pull_requests<'a>(
        &'a self,
        repository: &'a RemoteRepository,
        from: Option<&'a BranchName>,
        after: Option<&'a Mark>,
    ) -> Answer<'a, Page<PullRequest>> {
        Box::pin(self.open_ones(repository, from, after))
    }

    fn pull_request<'a>(&'a self, repository: &'a RemoteRepository, number: u64) -> Answer<'a, PullRequest> {
        Box::pin(self.by_number(repository, number))
    }

    fn source(&self, repository: &RemoteRepository, pull_request: &PullRequest) -> Option<Source> {
        // jira.atlassian.com/browse/BCLOUD-5814: Bitbucket keeps no ref for a pull request.
        let address = if pull_request.from_fork { pull_request.from_repository.clone()? } else { repository.https.clone() };
        Some(Source::Branch(address, pull_request.from.clone()))
    }

    fn new_pull_request_page(&self, repository: &RemoteRepository, new: &NewPullRequest) -> String {
        // A pull request is begun at the repository it comes from.
        let key = new.from_fork.as_ref().map_or_else(|| repository.key.clone(), |fork| format!("{}/{}", fork.owner, fork.name));
        let name = |branch: &BranchName| encoded(branch.as_bytes(), false);
        // `dest` is `workspace/slug::branch` where it is another repository.
        let into = if new.from_fork.is_some() {
            format!("{}%3A%3A{}", encoded(repository.key.as_bytes(), false), name(&new.into))
        } else {
            name(&new.into)
        };
        self.page_of(&key, &format!("/pull-requests/new?source={}&dest={into}", name(&new.from)))
    }

    fn checks<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Checks> {
        Box::pin(self.checks_of(repository, commit))
    }

    fn run_again<'a>(&'a self, repository: &'a RemoteRepository, check: &'a Check) -> Answer<'a, ()> {
        Box::pin(self.start_again(repository, check))
    }

    fn talk<'a>(&'a self, repository: &'a RemoteRepository, number: u64, since: SystemTime) -> Answer<'a, Talk> {
        Box::pin(self.said(repository, number, since))
    }

    fn rules<'a>(&'a self, repository: &'a RemoteRepository, branch: &'a BranchName) -> Answer<'a, Rules> {
        Box::pin(self.rules_of(repository, branch))
    }

    fn issues<'a>(&'a self, _repository: &'a RemoteRepository, _words: &'a str) -> Answer<'a, Vec<Issue>> {
        Box::pin(ready(Ok(Vec::new())))
    }

    fn people<'a>(&'a self, repository: &'a RemoteRepository, words: &'a str) -> Answer<'a, Vec<Mention>> {
        Box::pin(self.find_people(repository, words))
    }

    fn page(&self, repository: &RemoteRepository, place: Place<'_>) -> Option<String> {
        let rest = match place {
            Place::Repository => String::new(),
            Place::Branch(branch) => format!("/branch/{}", encoded(branch.as_bytes(), true)),
            Place::Commit(commit) => format!("/commits/{commit}"),
            // The two names have a carriage return between them, which no branch can have in it.
            Place::Comparison { into, from } => {
                format!("/branches/compare/{}%0D{}", encoded(from.as_bytes(), true), encoded(into.as_bytes(), true))
            }
            Place::NewIssue => return None,
        };
        Some(self.page_of(&repository.key, &rest))
    }

    fn permissions_page(&self) -> String {
        // The address asks for a sign-in and comes back to itself (tried on 2026-12-31), one that doesn't exist answers 404.
        format!("{}/account/settings/app-authorizations/", self.api.web())
    }

    fn author_picture<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Option<String>> {
        #[derive(Deserialize)]
        struct Commit {
            author: Option<Author>,
        }
        #[derive(Deserialize)]
        struct Author {
            user: Option<User>,
        }
        Box::pin(async move {
            let url = self.repo_url(&repository.key, &["commit", commit.as_str()], &[("fields", "author.user.links.avatar")])?;
            let commit: Commit = self.api.json(Ask::get(url)).await?;
            let user = commit.author.and_then(|author| author.user);
            Ok(picture::address(&self.api.account, user.as_ref().and_then(User::picture)))
        })
    }

    fn picture<'a>(&'a self, address: &'a str) -> Answer<'a, Picture> {
        Box::pin(picture::fetch(self.api.network(), &self.api.account, address))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_become_slugs() {
        for (name, wanted) in [
            ("Lighthouse", "lighthouse"),
            (" My  repo ", "my-repo"),
            ("a.b_c-d", "a.b_c-d"),
            ("größe", "gr-e"),
            ("..", ""),
            ("港", ""),
            ("../../user", "user"),
        ] {
            assert_eq!(slug(name), wanted, "{name}");
        }
    }

    #[test]
    fn a_filter_stays_one() {
        assert_eq!(quoted(r#"a" OR state = "MERGED\"#), r#""a\" OR state = \"MERGED\\""#);
    }

    #[test]
    fn addresses_lose_the_name_in_them() {
        assert_eq!(plain(Some("https://alexmoreau@bitbucket.org/a/b.git")).as_deref(), Some("https://bitbucket.org/a/b.git"));
        assert_eq!(plain(Some("nonsense")), None);
    }
}
