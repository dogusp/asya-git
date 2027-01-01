//! Bitbucket Data Center, 8.19 and newer: the oldest long term support release with drafts of pull requests
//! (confluence.atlassian.com/bitbucketserver, "Bitbucket Data Center release notes").
//!
//! | Call | Read at developer.atlassian.com/server/bitbucket/rest, 2026-12-31, in `v819`, `v904` and `v1100` |
//! | --- | --- |
//! | repositories, making one, forks, default branch | api-group-repository, api-group-project |
//! | projects, people | api-group-project, api-group-system-maintenance |
//! | pull requests, reviews and comments | api-group-pull-requests |
//! | checks | api-group-builds-and-deployments |
//! | rules | api-group-permission-management, `branch-permissions` |
//!
//! It has no issues, which are Jira's, no steps of a check, and no way to run one again: other programs report them. Its refs for pull
//! requests are not documented, so their branches are fetched.

mod pulls;
mod rules;

use std::{
    sync::Arc,
    time::{Duration, SystemTime},
};

use asya_for_git_model::{
    AccountId, BranchName, Capabilities, Capability, Check, CheckState, Failure, FailureKind, Issue, Mention, NewPullRequest,
    NewRepository, ObjectId, Owner, OwnerKind, PullRequest, RemoteAddress, RemoteRepository, Rules, Visibility,
};
use futures_util::future::ready;
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::json;
use url::Url;

use crate::{
    Answer, Checks, Mark, Page, Picture, Place, Service, Source, Talk,
    api::{Api, Ask, Refusal, if_shown, if_told, until_ready, when_made},
    links::{encoded, own, safe},
    page::{Place as Next, Pushable, Writable},
    picture,
    reading::{Each, Whole, branch, found, https_address, unexpected},
};

pub(crate) struct DataCenter {
    api: Api,
    capabilities: Capabilities,
}

/// A page of a list. It counts.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase", bound = "T: DeserializeOwned")]
struct Paged<T> {
    #[serde(default)]
    values: Each<T>,
    #[serde(default)]
    is_last_page: bool,
    next_page_start: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repository {
    slug: String,
    description: Option<String>,
    #[serde(default)]
    public: bool,
    #[serde(default)]
    archived: bool,
    /// The configured one, there or not. Only some answers have it.
    default_branch: Option<String>,
    project: Project,
    origin: Option<Origin>,
    links: Option<Links>,
    state: Option<String>,
    status_message: Option<String>,
}

#[derive(Deserialize)]
struct Origin {
    slug: String,
    project: Project,
}

#[derive(Deserialize)]
struct Project {
    key: String,
    name: Option<String>,
    /// Then everything in it is, whatever each repository says of itself.
    #[serde(default)]
    public: bool,
}

#[derive(Deserialize, Default)]
#[serde(default)]
struct Links {
    clone: Each<Link>,
    #[serde(rename = "self")]
    own: Each<Link>,
}

#[derive(Deserialize)]
struct Link {
    name: Option<String>,
    href: String,
}

impl Links {
    fn page(&self) -> Option<&str> {
        self.own.0.first().map(|link| link.href.as_str())
    }

    fn clone_address(&self, name: &str) -> Option<&str> {
        self.clone.0.iter().find(|link| link.name.as_deref() == Some(name)).map(|link| link.href.as_str())
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct User {
    id: Option<u64>,
    name: String,
    slug: Option<String>,
    display_name: Option<String>,
    email_address: Option<String>,
}

fn login(user: Option<User>) -> String {
    user.map_or_else(|| "Former user".to_owned(), |user| user.name)
}

/// A build another program reported.
#[derive(Deserialize)]
struct Build {
    key: String,
    name: Option<String>,
    state: String,
    description: Option<String>,
    url: Option<String>,
    parent: Option<String>,
    /// Milliseconds.
    duration: Option<u64>,
}

impl DataCenter {
    pub(crate) fn new(api: Api) -> Self {
        use Capability as C;
        let capabilities =
            Capabilities::new([C::CreateRepository, C::Fork, C::PullRequests, C::Drafts, C::Checks, C::BranchRules, C::Mentions]);
        Self { api, capabilities }
    }

    /// An address of the main part of the API.
    fn main_url(&self, path: &[&str], query: &[(&str, &str)]) -> Url {
        let path: Vec<&str> = ["api", "latest"].into_iter().chain(path.iter().copied()).collect();
        self.api.url(&path, query)
    }

    /// An address below a repository, whose key is `PROJECT/slug`.
    fn repo_url(&self, key: &str, rest: &[&str], query: &[(&str, &str)]) -> Result<Url, Failure> {
        let (project, slug) = found(key.split_once('/'))?;
        let path: Vec<&str> = ["projects", project, "repos", slug].into_iter().chain(rest.iter().copied()).collect();
        Ok(self.main_url(&path, query))
    }

    async fn paged<T: DeserializeOwned>(&self, mut url: Url, start: u64) -> Result<(Each<T>, Option<u64>), Refusal> {
        if start > 0 {
            url.query_pairs_mut().append_pair("start", &start.to_string());
        }
        let Paged { values, is_last_page, next_page_start } = self.api.json(Ask::polled(url)).await?;
        // One that doesn't go on would go round for ever.
        Ok((values, next_page_start.filter(|next| !is_last_page && *next > start)))
    }

    /// A list to its end, or for so many pages.
    async fn all<T: DeserializeOwned>(&self, url: Url, most: usize) -> Result<Whole<T>, Refusal> {
        let mut all = Whole::default();
        let mut start = 0;
        for _ in 0..most {
            let (items, next) = self.paged(url.clone(), start).await?;
            all.add(items);
            let Some(next) = next else { return Ok(all) };
            start = next;
        }
        all.is_partial = true;
        Ok(all)
    }

    fn page_of(&self, key: &str, rest: &str) -> String {
        let (project, slug) = key.split_once('/').unwrap_or((key, ""));
        // `~` marks a user's own place.
        let project = encoded(project.as_bytes(), false);
        format!("{}/projects/{project}/repos/{}{rest}", self.api.web(), encoded(slug.as_bytes(), false))
    }

    fn read_repository(&self, repository: Repository, writable: Option<&Pushable>) -> Option<RemoteRepository> {
        let host = &self.api.account.id.host;
        let key = format!("{}/{}", repository.project.key, repository.slug);
        let links = repository.links.unwrap_or_default();
        Some(RemoteRepository {
            description: repository.description.unwrap_or_default(),
            visibility: if repository.public || repository.project.public { Visibility::Public } else { Visibility::Private },
            default_branch: branch(repository.default_branch.as_deref()),
            // Over HTTPS the repositories lie below `scm`.
            https: https_address(host, links.clone_address("http"), &format!("scm/{}.git", key.to_lowercase()))?,
            is_empty: None,
            ssh: self.api.ssh(links.clone_address("ssh")),
            page: own(host, links.page()).unwrap_or_else(|| self.page_of(&key, "")),
            parent: repository.origin.map(|origin| format!("{}/{}", origin.project.key, origin.slug)),
            can_push: writable.and_then(|all| all.has(&key)),
            archived: repository.archived,
            owner: repository.project.key,
            name: repository.slug,
            key,
        })
    }

    /// The repositories this account may push to: a repository itself doesn't say it. `only` asks for those of one project.
    async fn writable(&self, only: Option<&str>) -> Result<Writable, Failure> {
        #[derive(Deserialize)]
        struct Key {
            slug: String,
            project: Project,
        }
        let mut query = vec![("permission", "REPO_WRITE"), ("limit", "1000")];
        query.extend(only.map(|project| ("projectkey", project)));
        let told = if_told(self.all::<Key>(self.main_url(&["repos"], &query), 10).await)?;
        // A refusal says nothing of who may push.
        let is_whole = told.as_ref().is_some_and(|told| !told.is_partial);
        let keys = told.unwrap_or_default().items.into_iter().map(|it| format!("{}/{}", it.project.key, it.slug)).collect();
        Ok(Some(Arc::new(Pushable { keys, is_whole })))
    }

    async fn list(&self, after: Option<&Mark>) -> Result<Page<RemoteRepository>, Failure> {
        let (start, writable) = match after {
            Some(Mark(Next::Start(start, writable))) => (*start, writable.clone()),
            _ => (0, None),
        };
        let writable = if writable.is_some() { writable } else { self.writable(None).await? };
        // Without a permission the public ones of everybody are in the list too.
        let url = self.main_url(&["repos"], &[("permission", "REPO_READ"), ("limit", "100")]);
        let (items, next) = self.paged::<Repository>(url, start).await?;
        let mut page = Page::of(items, |repository| self.read_repository(repository, writable.as_deref()), None);
        page.next = next.map(|next| Mark(Next::Start(next, writable)));
        Ok(page)
    }

    async fn one(&self, key: &str) -> Result<Repository, Failure> {
        Ok(self.api.json(Ask::get(self.repo_url(key, &[], &[])?)).await?)
    }

    async fn find(&self, key: &str) -> Result<RemoteRepository, Failure> {
        let repository = self.one(key).await?;
        let writable = self.writable(Some(&repository.project.key)).await?;
        let found = self.read_repository(repository, writable.as_deref()).ok_or_else(|| unexpected("the repository has no address"))?;
        let (default_branch, is_empty) = self.first_branch(&found.key).await?;
        Ok(RemoteRepository { default_branch, is_empty, ..found })
    }

    /// The branch it opens with, and whether it is empty. The newer call for this gives a name also when there is no such branch, so it can't
    /// tell an empty one.
    async fn first_branch(&self, key: &str) -> Result<(Option<BranchName>, Option<bool>), Failure> {
        #[derive(Deserialize)]
        struct Ref {
            id: String,
        }
        let answer = if_told(self.api.ask(Ask::get(self.repo_url(key, &["branches", "default"], &[])?)).await)?;
        Ok(match answer {
            // It has commits, but not on the branch that is set up as the default one. Or it isn't there.
            None => (None, None),
            // "If the repository is empty, 204 No Content will be returned."
            Some(answer) if answer.status == 204 => (None, Some(true)),
            Some(answer) => (branch(Some(&Api::read::<Ref>(&answer)?.id)), Some(false)),
        })
    }

    /// The key of the user's own place: `~` and the slug, which isn't always the name ("always use the `user.slug`"). None if the server
    /// doesn't tell them.
    async fn own_place(&self) -> Result<Option<String>, Failure> {
        let me = &self.api.account;
        let url = self.main_url(&["users"], &[("filter", me.login.as_str()), ("limit", "100")]);
        // The filter finds the name in others' names and addresses too.
        let users = if_told(self.all::<User>(url, 10).await)?.unwrap_or_default().items;
        let user = users.into_iter().find(|user| user.id.is_some_and(|id| id.to_string() == me.id.user));
        Ok(user.and_then(|user| user.slug).filter(|slug| !slug.is_empty()).map(|slug| format!("~{slug}")))
    }

    async fn find_owners(&self) -> Result<Vec<Owner>, Failure> {
        let me = &self.api.account;
        let own = self.own_place().await?;
        let mut all: Vec<Owner> =
            own.into_iter().map(|key| Owner { key, name: me.name.clone(), kind: OwnerKind::User, is_public: false }).collect();
        // Those who administer a project may always make repositories in it. Who else may is told only when it is done.
        let url = self.main_url(&["projects"], &[("permission", "PROJECT_ADMIN"), ("limit", "100")]);
        let projects = self.all::<Project>(url, 10).await?.items;
        all.extend(projects.into_iter().filter(|project| !project.key.starts_with('~')).map(|project| Owner {
            name: project.name.filter(|name| !name.is_empty()).unwrap_or_else(|| project.key.clone()),
            key: project.key,
            kind: OwnerKind::Group,
            is_public: project.public,
        }));
        Ok(all)
    }

    /// Who made a repository may push to it.
    fn made(&self, repository: Repository) -> Result<RemoteRepository, Failure> {
        let made = self.read_repository(repository, None).ok_or_else(|| unexpected("the new repository has no address"))?;
        Ok(RemoteRepository { can_push: Some(true), ..made })
    }

    async fn make(&self, new: &NewRepository) -> Result<RemoteRepository, Failure> {
        let body = json!({
            "name": new.name,
            "scmId": "git",
            "description": new.description,
            "public": new.visibility == Visibility::Public,
        });
        let ask = Ask::post(self.main_url(&["projects", &new.owner, "repos"], &[]), &body);
        let made: Repository = self.api.json(ask).await.map_err(|refusal| when_made(refusal, &new.name))?;
        self.made(made).map(|made| RemoteRepository { default_branch: None, is_empty: Some(true), ..made })
    }

    async fn copy(&self, repository: &RemoteRepository, to: Option<&Owner>) -> Result<RemoteRepository, Failure> {
        // Without a project it goes to the user's own place.
        let body = to.map_or_else(|| json!({}), |to| json!({ "project": { "key": to.key } }));
        let ask = Ask::post(self.repo_url(&repository.key, &[], &[])?, &body);
        let made: Repository = self.api.json(ask).await.map_err(|refusal| when_made(refusal, &repository.name))?;
        let key = format!("{}/{}", made.project.key, made.slug);
        let key = key.as_str();
        let made = until_ready(self.api.network(), || async move {
            let there = self.one(key).await?;
            match there.state.as_deref() {
                Some("INITIALISING") => Ok(None),
                Some("INITIALISATION_FAILED" | "OFFLINE") => {
                    let words = crate::text::cleaned(&there.status_message.unwrap_or_default(), None);
                    Err(Failure::with_details(FailureKind::Unknown, words))
                }
                _ => self.made(there).map(Some),
            }
        })
        .await?;
        Ok(RemoteRepository { default_branch: repository.default_branch.clone(), is_empty: repository.is_empty, ..made })
    }

    async fn checks_of(&self, commit: &ObjectId) -> Result<Checks, Failure> {
        // The newer list of a repository's builds wants the key of each; only this one has all of them.
        let url = self.api.url(&["build-status", "latest", "commits", commit.as_str()], &[("orderBy", "NEWEST"), ("limit", "100")]);
        let mut is_partial = false;
        let builds = if_shown(self.all::<Build>(url, 5).await, &mut is_partial)?.unwrap_or_default();
        is_partial |= builds.is_partial;
        Ok(Checks { all: builds.items.into_iter().map(read_build).collect(), is_partial })
    }

    async fn find_people(&self, repository: &RemoteRepository, words: &str) -> Result<Vec<Mention>, Failure> {
        let (project, slug) = found(repository.key.split_once('/'))?;
        let words = words.trim().trim_start_matches('@');
        let mut query =
            vec![("permission", "REPO_READ"), ("permission.projectKey", project), ("permission.repositorySlug", slug), ("limit", "50")];
        if !words.is_empty() {
            query.push(("filter", words));
        }
        let (users, _) = self.paged::<User>(self.main_url(&["users"], &query), 0).await?;
        Ok(users
            .0
            .into_iter()
            .map(|user| Mention {
                name: user.display_name.filter(|name| !name.is_empty()).unwrap_or_else(|| user.name.clone()),
                // The documentation knows none for this list.
                avatar: None,
                login: user.name,
                // A company's own server shows these to its people everywhere.
                email: user.email_address.filter(|address| address.contains('@')),
            })
            .collect())
    }
}

/// The state of a build.
fn build_state(state: &str) -> CheckState {
    match state {
        "SUCCESSFUL" => CheckState::Passed,
        "FAILED" => CheckState::Failed,
        "CANCELLED" => CheckState::Cancelled,
        "INPROGRESS" => CheckState::Running,
        // `UNKNOWN`, and what comes one day.
        _ => CheckState::Skipped,
    }
}

fn read_build(build: Build) -> Check {
    Check {
        name: build.name.filter(|name| !name.is_empty()).unwrap_or_else(|| build.key.clone()),
        key: build.key,
        group: build.parent.filter(|parent| !parent.is_empty()),
        state: build_state(&build.state),
        summary: build.description.unwrap_or_default(),
        seconds: build.duration.map(|time| Duration::from_millis(time).as_secs()),
        page: safe(build.url.as_deref()),
        steps: Vec::new(),
        can_run_again: false,
    }
}

impl Service for DataCenter {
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
        self.api.knows(address, &[])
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
            let parts = self.api.parts(address)?;
            match parts.as_slice() {
                [scm, project, slug] if scm == "scm" => self.find(&format!("{project}/{slug}")).await,
                [project, slug] => self.find(&format!("{project}/{slug}")).await,
                _ => Err(Failure::new(FailureKind::NotFound)),
            }
        })
    }

    fn fork<'a>(&'a self, repository: &'a RemoteRepository, to: Option<&'a Owner>) -> Answer<'a, RemoteRepository> {
        Box::pin(self.copy(repository, to))
    }

    fn default_branch<'a>(&'a self, repository: &'a RemoteRepository) -> Answer<'a, Option<BranchName>> {
        Box::pin(async move { Ok(self.first_branch(&repository.key).await?.0) })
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
        let address = if pull_request.from_fork { pull_request.from_repository.clone()? } else { repository.https.clone() };
        Some(Source::Branch(address, pull_request.from.clone()))
    }

    fn new_pull_request_page(&self, repository: &RemoteRepository, new: &NewPullRequest) -> String {
        // A pull request is begun at the repository it comes from.
        let key = new.from_fork.as_ref().map_or_else(|| repository.key.clone(), |fork| format!("{}/{}", fork.owner, fork.name));
        let name = |branch: &BranchName| format!("refs%2Fheads%2F{}", encoded(branch.as_bytes(), false));
        self.page_of(&key, &format!("/pull-requests?create&sourceBranch={}&targetBranch={}", name(&new.from), name(&new.into)))
    }

    fn checks<'a>(&'a self, _repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Checks> {
        Box::pin(self.checks_of(commit))
    }

    fn run_again<'a>(&'a self, _repository: &'a RemoteRepository, _check: &'a Check) -> Answer<'a, ()> {
        let words = "Another program reported this check; it can't be run again from here.";
        Box::pin(ready(Err(Failure::with_details(FailureKind::NoPermission, words))))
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
        let name = |branch: &BranchName| format!("refs%2Fheads%2F{}", encoded(branch.as_bytes(), false));
        let rest = match place {
            Place::Repository => "/browse".to_owned(),
            Place::Branch(branch) => format!("/browse?at={}", name(branch)),
            Place::Commit(commit) => format!("/commits/{commit}"),
            Place::Comparison { into, from } => format!("/compare/commits?sourceBranch={}&targetBranch={}", name(from), name(into)),
            Place::NewIssue => return None,
        };
        Some(self.page_of(&repository.key, &rest))
    }

    fn permissions_page(&self) -> String {
        // The user's own settings, where the authorized applications are a part. The address of that part itself is not documented.
        format!("{}/account", self.api.web())
    }

    fn author_picture<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Option<String>> {
        #[derive(Deserialize)]
        struct Commit {
            author: Option<Author>,
        }
        // Somebody without an account has a name and an address only.
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Author {
            avatar_url: Option<String>,
        }
        Box::pin(async move {
            // Only the list of commits can be asked for pictures.
            let query = [("until", commit.as_str()), ("limit", "1"), ("avatarSize", "96"), ("avatarScheme", "https")];
            let (commits, _) = self.paged::<Commit>(self.repo_url(&repository.key, &["commits"], &query)?, 0).await?;
            let given = commits.0.into_iter().next().and_then(|commit| commit.author).and_then(|author| author.avatar_url);
            // It may be one without the server.
            let home = Url::parse(&self.api.web()).ok();
            let whole = given.and_then(|given| home?.join(&given).ok());
            Ok(picture::address(&self.api.account, whole.as_ref().map(Url::as_str)))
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
    fn every_state_is_known() {
        for (state, wanted) in [
            ("SUCCESSFUL", CheckState::Passed),
            ("FAILED", CheckState::Failed),
            ("INPROGRESS", CheckState::Running),
            ("CANCELLED", CheckState::Cancelled),
            ("UNKNOWN", CheckState::Skipped),
            ("SOMETHING_NEW", CheckState::Skipped),
        ] {
            assert_eq!(build_state(state), wanted, "{state}");
        }
    }
}
