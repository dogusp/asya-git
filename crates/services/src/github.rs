//! GitHub and GitHub Enterprise Server, 3.19 and newer: the oldest that GitHub itself supported on 2026-12-31
//! (docs.github.com/en/enterprise-server/admin/all-releases). Every field and call here is in its description of the API too
//! (github.com/github/rest-api-description, `ghes-3.19`; docs.github.com/public/ghes-3.19/schema.docs-enterprise.graphql).
//!
//! | Call | Read at docs.github.com/en, 2026-12-31 |
//! | --- | --- |
//! | repositories, making one | rest/repos/repos |
//! | forks | rest/repos/forks |
//! | rules | rest/repos/rules, "Get rules for a branch"; graphql/reference, `RefUpdateRule` |
//! | running a job again | rest/actions/workflow-runs, "Re-run a job from a workflow run" |
//! | everything else | graphql/reference |
//!
//! GraphQL is used where it saves calls: the checks of fifty pull requests come with them in one call instead of 101, a commit's checks with
//! their steps in one instead of one for each workflow, and what was said at a pull request in one instead of three. It follows a repository
//! that was renamed by itself, for which REST redirects.

mod checks;
mod pulls;
mod rules;

use std::time::{Duration, SystemTime};

use asya_for_git_model::{
    AccountId, BranchName, Capabilities, Capability, Check, Failure, FailureKind, Issue, Mention, NewPullRequest, NewRepository, ObjectId,
    Owner, OwnerKind, PullRequest, RefName, RemoteAddress, RemoteRepository, Rules, Visibility,
};
use serde::Deserialize;
use serde_json::{Value, json};

use crate::{
    Answer, Checks, Mark, Page, Picture, Place, Service, Source, Talk,
    api::{Api, Ask, Partly, until_ready, when_made},
    links::{encoded, own},
    page::Place as Next,
    picture,
    reading::{Each, branch, found, https_address, unexpected},
};

pub(crate) struct GitHub {
    api: Api,
    capabilities: Capabilities,
}

/// A repository in REST.
#[derive(Deserialize)]
struct Repo {
    full_name: String,
    description: Option<String>,
    html_url: Option<String>,
    clone_url: Option<String>,
    ssh_url: Option<String>,
    default_branch: Option<String>,
    #[serde(default = "yes")]
    private: bool,
    visibility: Option<String>,
    #[serde(default)]
    archived: bool,
    parent: Option<Parent>,
    permissions: Option<Permissions>,
}

/// What isn't said to be public is taken as private.
fn yes() -> bool {
    true
}

#[derive(Deserialize)]
struct Parent {
    full_name: String,
}

/// What `RepositoryPermission` says of a push. None for nothing, and for a word this version does not know.
fn may_push(permission: Option<&str>) -> Option<bool> {
    match permission? {
        "WRITE" | "MAINTAIN" | "ADMIN" => Some(true),
        "READ" | "TRIAGE" => Some(false),
        _ => None,
    }
}

#[derive(Deserialize)]
struct Permissions {
    push: Option<bool>,
}

/// A repository in GraphQL.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Node {
    name_with_owner: String,
    description: Option<String>,
    visibility: Option<String>,
    is_archived: bool,
    is_empty: Option<bool>,
    viewer_permission: Option<String>,
    url: Option<String>,
    ssh_url: Option<String>,
    default_branch_ref: Option<Named>,
    parent: Option<ParentNode>,
}

#[derive(Deserialize)]
struct Named {
    name: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ParentNode {
    name_with_owner: String,
}

/// Every answer about one repository.
#[derive(Deserialize)]
struct Within<T> {
    repository: Option<T>,
}

/// The commit an answer is about.
#[derive(Deserialize)]
struct Object<T> {
    object: Option<T>,
}

const REPOSITORY: &str = "query($owner: String!, $name: String!) { repository(owner: $owner, name: $name) {
    nameWithOwner description visibility isArchived isEmpty viewerPermission url sshUrl defaultBranchRef { name } parent { nameWithOwner } } }";

const OWNERS: &str = "query($after: String) { viewer { organizations(first: 100, after: $after) {
    pageInfo { hasNextPage endCursor } nodes { login name viewerCanCreateRepositories } } } }";

const AUTHOR: &str = "query($owner: String!, $name: String!, $commit: GitObjectID!) { repository(owner: $owner, name: $name) {
    object(oid: $commit) { ... on Commit { author { avatarUrl(size: 96) } } } } }";

/// Where a list goes on, in GraphQL.
#[derive(Debug, Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct PageInfo {
    has_next_page: bool,
    end_cursor: Option<String>,
    has_previous_page: bool,
    start_cursor: Option<String>,
}

impl PageInfo {
    fn next(self) -> Option<String> {
        self.end_cursor.filter(|_| self.has_next_page)
    }

    fn previous(self) -> Option<String> {
        self.start_cursor.filter(|_| self.has_previous_page)
    }
}

impl GitHub {
    pub(crate) fn new(api: Api) -> Self {
        use Capability as C;
        let mut all = vec![
            C::CreateRepository,
            C::Fork,
            C::PullRequests,
            C::Drafts,
            C::Checks,
            C::RunChecksAgain,
            C::CheckSteps,
            C::BranchRules,
            C::Issues,
            C::Mentions,
        ];
        // Only a company has an inside: its own server, or one at GitHub with an address of its own (docs.github.com/en/rest/repos/repos).
        if api.account.id.host.as_str() != "github.com" {
            all.push(C::InternalRepositories);
        }
        Self { api, capabilities: Capabilities::new(all) }
    }

    fn is_public_server(&self) -> bool {
        self.api.account.id.host.as_str() == "github.com"
    }

    /// Owner and name for a question.
    fn names(repository: &RemoteRepository) -> Result<(&str, &str), Failure> {
        found(repository.key.split_once('/'))
    }

    /// Asks about one repository with GraphQL. `more` are the other variables.
    async fn about<T: serde::de::DeserializeOwned>(
        &self,
        repository: &RemoteRepository,
        query: &str,
        more: Value,
    ) -> Result<Partly<T>, Failure> {
        let (owner, name) = Self::names(repository)?;
        let mut variables = json!({ "owner": owner, "name": name });
        if let (Value::Object(all), Value::Object(more)) = (&mut variables, more) {
            all.extend(more);
        }
        let Partly { data, failure } = self.api.graphql::<Within<T>>(query, variables).await?;
        match (data.repository, failure) {
            (Some(data), failure) => Ok(Partly { data, failure }),
            (None, failure) => Err(failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound))),
        }
    }

    /// Asks for one repository. GraphQL says whether it is empty, and finds it under its old name too.
    async fn one(&self, owner: &str, name: &str) -> Result<RemoteRepository, Failure> {
        let Partly { data, failure } = self.api.graphql::<Within<Node>>(REPOSITORY, json!({ "owner": owner, "name": name })).await?;
        match data.repository {
            Some(node) => self.read_node(node).ok_or_else(|| unexpected("the repository has no name")),
            None => Err(failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound))),
        }
    }

    fn read_node(&self, node: Node) -> Option<RemoteRepository> {
        let host = &self.api.account.id.host;
        let (owner, name) = node.name_with_owner.split_once('/')?;
        Some(RemoteRepository {
            owner: owner.to_owned(),
            name: name.to_owned(),
            description: node.description.unwrap_or_default(),
            visibility: visibility(node.visibility.as_deref(), true),
            default_branch: branch(node.default_branch_ref.as_ref().map(|it| it.name.as_str())),
            https: https_address(host, node.url.map(|url| format!("{url}.git")).as_deref(), &format!("{}.git", node.name_with_owner))?,
            is_empty: node.is_empty,
            ssh: self.api.ssh(node.ssh_url.as_deref()),
            page: self.page_of(&node.name_with_owner, ""),
            parent: node.parent.map(|parent| parent.name_with_owner),
            can_push: may_push(node.viewer_permission.as_deref()),
            archived: node.is_archived,
            key: node.name_with_owner,
        })
    }

    fn read_repo(&self, repo: Repo) -> Option<RemoteRepository> {
        let host = &self.api.account.id.host;
        let (owner, name) = repo.full_name.split_once('/')?;
        Some(RemoteRepository {
            owner: owner.to_owned(),
            name: name.to_owned(),
            description: repo.description.unwrap_or_default(),
            visibility: visibility(repo.visibility.as_deref(), repo.private),
            default_branch: branch(repo.default_branch.as_deref()),
            https: https_address(host, repo.clone_url.as_deref(), &format!("{}.git", repo.full_name))?,
            is_empty: None,
            ssh: self.api.ssh(repo.ssh_url.as_deref()),
            page: own(host, repo.html_url.as_deref()).unwrap_or_else(|| self.page_of(&repo.full_name, "")),
            parent: repo.parent.map(|parent| parent.full_name),
            can_push: repo.permissions.and_then(|may| may.push),
            archived: repo.archived,
            key: repo.full_name,
        })
    }

    fn page_of(&self, key: &str, rest: &str) -> String {
        format!("{}/{}{rest}", self.api.web(), encoded(key.as_bytes(), true))
    }

    fn is_me(&self, owner: &str) -> bool {
        owner.eq_ignore_ascii_case(&self.api.account.login)
    }

    async fn find_owners(&self) -> Result<Vec<Owner>, Failure> {
        #[derive(Deserialize)]
        struct Data {
            viewer: Viewer,
        }
        #[derive(Deserialize)]
        struct Viewer {
            organizations: Organizations,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Organizations {
            #[serde(default)]
            page_info: PageInfo,
            #[serde(default)]
            nodes: Each<Organization>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Organization {
            login: String,
            name: Option<String>,
            #[serde(default)]
            viewer_can_create_repositories: bool,
        }
        let me = &self.api.account;
        let mut all = vec![Owner { key: me.login.clone(), name: me.name.clone(), kind: OwnerKind::User, is_public: false }];
        let mut after = None;
        // Nobody is in more than a thousand.
        for _ in 0..10 {
            // An organisation that wants a sign-in of its own (SAML) is an error beside the others.
            let organizations = self.api.graphql::<Data>(OWNERS, json!({ "after": after })).await?.data.viewer.organizations;
            all.extend(organizations.nodes.0.into_iter().filter(|it| it.viewer_can_create_repositories).map(|it| Owner {
                name: it.name.filter(|name| !name.is_empty()).unwrap_or_else(|| it.login.clone()),
                key: it.login,
                kind: OwnerKind::Group,
                is_public: false,
            }));
            after = organizations.page_info.next();
            if after.is_none() {
                break;
            }
        }
        Ok(all)
    }

    async fn make(&self, new: &NewRepository) -> Result<RemoteRepository, Failure> {
        let mut body = json!({ "name": new.name, "description": new.description, "private": new.visibility != Visibility::Public });
        let url = if self.is_me(&new.owner) {
            self.api.url(&["user", "repos"], &[])
        } else {
            body["visibility"] = json!(match new.visibility {
                Visibility::Public => "public",
                Visibility::Internal => "internal",
                Visibility::Private => "private",
            });
            self.api.url(&["orgs", &new.owner, "repos"], &[])
        };
        let made: Repo = self.api.json(Ask::post(url, &body)).await.map_err(|refusal| when_made(refusal, &new.name))?;
        // It has a default branch in its settings, but no commits.
        let made = self.read_repo(made).ok_or_else(|| unexpected("the new repository has no name"))?;
        Ok(RemoteRepository { default_branch: None, is_empty: Some(true), can_push: Some(true), ..made })
    }

    async fn copy(&self, repository: &RemoteRepository, to: Option<&Owner>) -> Result<RemoteRepository, Failure> {
        let (owner, name) = Self::names(repository)?;
        let body = match to.filter(|to| !self.is_me(&to.key)) {
            Some(to) => json!({ "organization": to.key }),
            None => json!({}),
        };
        let url = self.api.url(&["repos", owner, name, "forks"], &[]);
        // Somebody who has a fork already gets that one.
        let made: Repo = self.api.json(Ask::post(url, &body)).await.map_err(|refusal| when_made(refusal, name))?;
        let made = self.read_repo(made).ok_or_else(|| unexpected("the fork has no name"))?;
        if repository.is_empty == Some(true) || repository.default_branch.is_none() {
            return Ok(RemoteRepository { can_push: Some(true), is_empty: repository.is_empty, ..made });
        }
        // "You may have to wait a short period of time before you can access the git objects." Its default branch is there when they are.
        let (owner, name) = Self::names(&made)?;
        until_ready(self.api.network(), || async move {
            match self.one(owner, name).await {
                Ok(there) => Ok(Some(there).filter(|there| there.default_branch.is_some())),
                Err(failure) if failure.kind == FailureKind::NotFound => Ok(None),
                Err(failure) => Err(failure),
            }
        })
        .await
    }

    async fn find_issues(&self, repository: &RemoteRepository, words: &str) -> Result<Vec<Issue>, Failure> {
        #[derive(Deserialize)]
        struct Data {
            repository: Option<Numbered>,
            #[serde(default)]
            search: List,
        }
        #[derive(Deserialize)]
        struct Numbered {
            issue: Option<Found>,
            #[serde(default)]
            issues: List,
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct List {
            nodes: Each<Found>,
        }
        #[derive(Deserialize)]
        struct Found {
            number: u64,
            title: String,
        }
        let (owner, name) = Self::names(repository)?;
        let number = words.trim().trim_start_matches('#').parse::<i32>().ok().filter(|number| *number > 0);
        let words = plain_words(words);
        // Only what is asked for stands in the question, as a search costs more than a list.
        let mut variables = json!({ "owner": owner, "name": name });
        let (mut names, mut inner, mut search) = (String::new(), String::new(), "");
        if words.is_empty() {
            inner += "issues(first: 50, states: OPEN, orderBy: { field: UPDATED_AT, direction: DESC }) { nodes { number title } }";
        } else {
            names += ", $words: String!";
            search = "search(type: ISSUE, first: 30, query: $words) { nodes { ... on Issue { number title } } }";
            variables["words"] = json!(format!("repo:{} is:issue is:open in:title {words}", repository.key));
        }
        if let Some(number) = number {
            names += ", $number: Int!";
            inner += " issue(number: $number) { number title }";
            variables["number"] = json!(number);
        }
        // A variable that is declared has to be used, so the repository is asked for its name at least.
        let query = format!(
            "query($owner: String!, $name: String!{names}) {{ repository(owner: $owner, name: $name) {{ name {inner} }} {search} }}"
        );
        // A number that is a pull request's is an error beside the rest.
        let Partly { data, failure } = self.api.graphql::<Data>(&query, variables).await?;
        let (by_number, latest) = match data.repository {
            Some(it) => (it.issue, it.issues.nodes.0),
            // Without words the list is all that was asked for.
            None if words.is_empty() => return Err(failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound))),
            None => (None, Vec::new()),
        };
        let mut all: Vec<Issue> = Vec::new();
        for issue in by_number.into_iter().chain(latest).chain(data.search.nodes.0) {
            if all.iter().all(|other| other.number != issue.number) {
                all.push(Issue { number: issue.number, title: issue.title });
            }
        }
        Ok(all)
    }

    async fn find_people(&self, repository: &RemoteRepository, words: &str) -> Result<Vec<Mention>, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            mentionable_users: List,
        }
        #[derive(Deserialize)]
        struct List {
            #[serde(default)]
            nodes: Each<Person>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Person {
            login: String,
            name: Option<String>,
            database_id: Option<u64>,
            avatar_url: Option<String>,
        }
        const PEOPLE: &str = "query($owner: String!, $name: String!, $words: String) { repository(owner: $owner, name: $name) {
            mentionableUsers(first: 50, query: $words) { nodes { login name databaseId avatarUrl(size: 96) } } } }";
        let words = Some(words.trim().trim_start_matches('@')).filter(|words| !words.is_empty());
        let data: Data = self.about(repository, PEOPLE, json!({ "words": words })).await?.data;
        let is_public = self.is_public_server();
        Ok(data
            .mentionable_users
            .nodes
            .0
            .into_iter()
            .map(|person| Mention {
                // docs.github.com/en/account-and-profile/reference/email-addresses-reference, "Your noreply email address". What form own servers
                // have is not said there.
                email: person.database_id.filter(|_| is_public).map(|id| format!("{id}+{}@users.noreply.github.com", person.login)),
                name: person.name.filter(|name| !name.is_empty()).unwrap_or_else(|| person.login.clone()),
                avatar: picture::address(&self.api.account, person.avatar_url.as_deref()),
                login: person.login,
            })
            .collect())
    }
}

/// Words for a search without anything that has a meaning there, such as `author:` or quotes.
fn plain_words(words: &str) -> String {
    let words: String = words.chars().map(|c| if c.is_alphanumeric() || "-_.".contains(c) { c } else { ' ' }).collect();
    // `-word` leaves out, and `AND`, `OR` and `NOT` join.
    let is_word = |word: &&str| !word.is_empty() && !["AND", "OR", "NOT"].contains(word);
    words.split_whitespace().map(|word| word.trim_start_matches(['-', '.'])).filter(is_word).collect::<Vec<_>>().join(" ")
}

fn visibility(told: Option<&str>, is_private: bool) -> Visibility {
    match told.map(str::to_ascii_lowercase).as_deref() {
        Some("public") => Visibility::Public,
        Some("internal") => Visibility::Internal,
        Some(_) => Visibility::Private,
        None if is_private => Visibility::Private,
        None => Visibility::Public,
    }
}

impl Service for GitHub {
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
        // docs.github.com/en/authentication/troubleshooting-ssh/using-ssh-over-the-https-port
        self.api.knows(address, if self.is_public_server() { &["ssh.github.com"] } else { &[] })
    }

    fn repositories<'a>(&'a self, after: Option<&'a Mark>) -> Answer<'a, Page<RemoteRepository>> {
        Box::pin(async move {
            let first = || self.api.url(&["user", "repos"], &[("per_page", "100"), ("sort", "pushed")]);
            let url = after.and_then(Mark::url).cloned().unwrap_or_else(first);
            let (repos, next) = self.api.list::<Repo>(Ask::polled(url)).await?;
            Ok(Page::of(repos, |repo| self.read_repo(repo), next.map(|url| Mark(Next::At(url)))))
        })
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
                [owner, name] => self.one(owner, name).await,
                _ => Err(Failure::new(FailureKind::NotFound)),
            }
        })
    }

    fn fork<'a>(&'a self, repository: &'a RemoteRepository, to: Option<&'a Owner>) -> Answer<'a, RemoteRepository> {
        Box::pin(self.copy(repository, to))
    }

    fn default_branch<'a>(&'a self, repository: &'a RemoteRepository) -> Answer<'a, Option<BranchName>> {
        Box::pin(async move {
            let (owner, name) = Self::names(repository)?;
            Ok(self.one(owner, name).await?.default_branch)
        })
    }

    fn pull_requests<'a>(
        &'a self,
        repository: &'a RemoteRepository,
        from: Option<&'a BranchName>,
        after: Option<&'a Mark>,
    ) -> Answer<'a, Page<PullRequest>> {
        Box::pin(self.open_ones(repository, from, after.and_then(Mark::cursor)))
    }

    fn pull_request<'a>(&'a self, repository: &'a RemoteRepository, number: u64) -> Answer<'a, PullRequest> {
        Box::pin(self.by_number(repository, number))
    }

    fn source(&self, _repository: &RemoteRepository, pull_request: &PullRequest) -> Option<Source> {
        // docs.github.com/en/pull-requests, "Checking out pull requests locally"
        RefName::new(format!("refs/pull/{}/head", pull_request.number)).ok().map(Source::Ref)
    }

    fn new_pull_request_page(&self, repository: &RemoteRepository, new: &NewPullRequest) -> String {
        // docs.github.com/en/pull-requests, "Using query parameters to create a pull request"
        let name = |name: &str| encoded(name.as_bytes(), false);
        let whose = match &new.from_fork {
            // Two repositories of one owner. Only here the documented form names the wrong one; this one is what GitHub's own page writes.
            Some(fork) if fork.owner.eq_ignore_ascii_case(&repository.owner) => format!("{}:{}:", name(&fork.owner), name(&fork.name)),
            // An owner has one fork of a repository, so GitHub finds it whatever its name is.
            Some(fork) => format!("{}:", name(&fork.owner)),
            None => String::new(),
        };
        let from = whose + &encoded(new.from.as_bytes(), true);
        self.page_of(&repository.key, &format!("/compare/{}...{from}?quick_pull=1", encoded(new.into.as_bytes(), true)))
    }

    fn checks<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Checks> {
        Box::pin(self.checks_of(repository, commit))
    }

    fn run_again<'a>(&'a self, repository: &'a RemoteRepository, check: &'a Check) -> Answer<'a, ()> {
        Box::pin(self.rerun(repository, check))
    }

    fn talk<'a>(&'a self, repository: &'a RemoteRepository, number: u64, since: SystemTime) -> Answer<'a, Talk> {
        Box::pin(self.said(repository, number, since))
    }

    fn rules<'a>(&'a self, repository: &'a RemoteRepository, branch: &'a BranchName) -> Answer<'a, Rules> {
        Box::pin(self.rules_of(repository, branch))
    }

    fn issues<'a>(&'a self, repository: &'a RemoteRepository, words: &'a str) -> Answer<'a, Vec<Issue>> {
        Box::pin(self.find_issues(repository, words))
    }

    fn people<'a>(&'a self, repository: &'a RemoteRepository, words: &'a str) -> Answer<'a, Vec<Mention>> {
        Box::pin(self.find_people(repository, words))
    }

    fn page(&self, repository: &RemoteRepository, place: Place<'_>) -> Option<String> {
        let name = |branch: &BranchName| encoded(branch.as_bytes(), true);
        let rest = match place {
            Place::Repository => String::new(),
            Place::Branch(branch) => format!("/tree/{}", name(branch)),
            Place::Commit(commit) => format!("/commit/{commit}"),
            Place::Comparison { into, from } => format!("/compare/{}...{}", name(into), name(from)),
            Place::NewIssue => "/issues/new".to_owned(),
        };
        Some(self.page_of(&repository.key, &rest))
    }

    fn permissions_page(&self) -> String {
        // docs.github.com/en/apps/oauth-apps/using-oauth-apps/reviewing-your-authorized-applications-oauth; the address asks for a sign-in and
        // comes back to itself (tried on 2026-12-31), one that doesn't exist answers 404.
        format!("{}/settings/applications", self.api.web())
    }

    fn groups_page(&self, application: &str) -> Option<String> {
        // docs.github.com/en/organizations/managing-oauth-access-to-your-organizations-data/about-oauth-app-access-restrictions: "When you create
        // a new organization, OAuth app access restrictions are enabled by default." No answer of the API tells of what is left out for it.
        // The address: docs.github.com/en/apps/oauth-apps/building-oauth-apps/authorizing-oauth-apps, "Directing users to review their access".
        self.is_public_server().then(|| format!("{}/settings/connections/applications/{application}", self.api.web()))
    }

    fn author_picture<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Option<String>> {
        #[derive(Deserialize)]
        struct Commit {
            author: Option<Author>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Author {
            avatar_url: Option<String>,
        }
        Box::pin(async move {
            let data: Object<Commit> = self.about(repository, AUTHOR, json!({ "commit": commit.as_str() })).await?.data;
            let address = data.object.and_then(|commit| commit.author).and_then(|author| author.avatar_url);
            Ok(picture::address(&self.api.account, address.as_deref()))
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
    fn typed_words_have_no_meaning_in_a_search() {
        for (typed, wanted) in [
            ("lamp flicker", "lamp flicker"),
            ("author:somebody \"x\" repo:other/one", "author somebody x repo other one"),
            ("-label foo OR bar", "label foo bar"),
            ("größe #12", "größe 12"),
            ("  \"' ", ""),
        ] {
            assert_eq!(plain_words(typed), wanted, "{typed}");
        }
    }

    #[test]
    fn unknown_visibilities_are_taken_as_private() {
        assert_eq!(visibility(Some("PUBLIC"), true), Visibility::Public);
        assert_eq!(visibility(Some("internal"), true), Visibility::Internal);
        assert_eq!(visibility(Some("secret"), false), Visibility::Private);
        assert_eq!(visibility(None, false), Visibility::Public);
    }
}
