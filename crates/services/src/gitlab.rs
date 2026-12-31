//! GitLab, at gitlab.com and on own servers from 18.0 on. GitLab itself maintained 19.5 to 19.7 on 2026-12-31
//! (docs.gitlab.com/policy/maintenance); servers a major version behind are common, and nothing here needs a newer one: what an older one
//! doesn't tell is left out.
//!
//! | Call | Read at docs.gitlab.com/api, 2026-12-31 |
//! | --- | --- |
//! | repositories, making one, people | projects |
//! | forks | `project_forks` |
//! | owners | groups |
//! | merge requests | graphql/reference, `Project.mergeRequests` |
//! | checks | commits, pipelines, jobs; `pipeline_id` of a status in GitLab's own `lib/api/entities/commit_status.rb` (v18.0.0) |
//! | who may push | projects; graphql/reference, `ProjectPermissions.pushCode` |
//! | reviews and comments | notes, `merge_request_approvals`, `merge_requests` |
//! | rules | branches, `protected_branches`, `project_push_rules` |
//! | issues | issues |
//! | pictures | avatar |
//!
//! GraphQL is used for merge requests, since their list in REST lacks the pipeline and would need a call for each, and for who may push, since
//! REST tells only the level in the project and in its own group, not one that comes from a group it is shared with. The rest needs one call
//! or two in REST, whose answers have changed less over the versions.

mod checks;
mod merges;
mod rules;

use std::{
    collections::HashMap,
    time::{Duration, SystemTime},
};

use asya_for_git_model::{
    AccountId, BranchName, Capabilities, Capability, Check, Failure, FailureKind, Issue, Mention, NewPullRequest, NewRepository, ObjectId,
    Owner, OwnerKind, PullRequest, RefName, RemoteAddress, RemoteRepository, Rules, Visibility,
};
use serde::Deserialize;
use serde_json::json;
use url::Url;

use crate::{
    Answer, Checks, Mark, Page, Picture, Place, Service, Source, Talk,
    api::{Api, Ask, until_ready, when_made},
    links::{encoded, own},
    page::Place as Next,
    picture,
    reading::{Each, branch, https_address, unexpected},
};

pub(crate) struct GitLab {
    api: Api,
    capabilities: Capabilities,
}

/// Levels of access: `docs.gitlab.com/api/access_requests`, "Valid access levels".
const DEVELOPER: u64 = 30;
const MAINTAINER: u64 = 40;
const OWNER: u64 = 50;
/// How the key of a group begins. The number after it is its id; the user's own place has the key [`ME`].
const GROUP: &str = "group:";
const ME: &str = "user";

#[derive(Deserialize)]
struct Project {
    id: Option<u64>,
    path_with_namespace: String,
    description: Option<String>,
    http_url_to_repo: Option<String>,
    ssh_url_to_repo: Option<String>,
    web_url: Option<String>,
    default_branch: Option<String>,
    visibility: Option<String>,
    #[serde(default)]
    archived: bool,
    empty_repo: Option<bool>,
    forked_from_project: Option<Parent>,
    permissions: Option<Permissions>,
    import_status: Option<String>,
    import_error: Option<String>,
}

#[derive(Deserialize)]
struct Parent {
    path_with_namespace: String,
}

#[derive(Deserialize)]
struct Permissions {
    project_access: Option<Access>,
    group_access: Option<Access>,
}

#[derive(Deserialize)]
struct Access {
    access_level: u64,
}

impl Project {
    /// The higher of the two levels that are told.
    fn level(&self) -> u64 {
        let level = |access: &Option<Access>| access.as_ref().map_or(0, |access| access.access_level);
        self.permissions.as_ref().map_or(0, |may| level(&may.project_access).max(level(&may.group_access)))
    }
}

#[derive(Deserialize)]
struct User {
    username: String,
    name: Option<String>,
    avatar_url: Option<String>,
}

const MAY_PUSH: &str = "query($ids: [ID!]) { projects(ids: $ids, first: 100) { nodes { fullPath userPermissions { pushCode } } } }";

#[derive(Deserialize)]
struct Group {
    id: u64,
    full_path: String,
    full_name: Option<String>,
    project_creation_level: Option<String>,
}

impl GitLab {
    pub(crate) fn new(api: Api) -> Self {
        use Capability as C;
        let mut all = vec![
            C::CreateRepository,
            C::Fork,
            C::PullRequests,
            C::Drafts,
            C::Checks,
            C::RunChecksAgain,
            C::BranchRules,
            C::Issues,
            C::Mentions,
        ];
        // docs.gitlab.com/user/public_access: "Internal visibility is not available on GitLab.com" for new ones.
        if api.account.id.host.as_str() != "gitlab.com" {
            all.push(C::InternalRepositories);
        }
        Self { api, capabilities: Capabilities::new(all) }
    }

    /// An address below a project. Its path is one part of the address, slashes and all.
    fn project_url(&self, key: &str, rest: &[&str], query: &[(&str, &str)]) -> Url {
        let path: Vec<&str> = ["projects", key].into_iter().chain(rest.iter().copied()).collect();
        self.api.url(&path, query)
    }

    fn page_of(&self, key: &str, rest: &str) -> String {
        format!("{}/{}{rest}", self.api.web(), encoded(key.as_bytes(), true))
    }

    async fn project(&self, key: &str) -> Result<Project, Failure> {
        Ok(self.api.json(Ask::get(self.project_url(key, &[], &[]))).await?)
    }

    /// Asks who may push where the level alone doesn't say yes: groups a project is shared with are not in it.
    async fn who_may_push(&self, projects: &[Project]) -> Result<HashMap<String, bool>, Failure> {
        #[derive(Deserialize)]
        struct Data {
            projects: Option<List>,
        }
        #[derive(Deserialize)]
        struct List {
            #[serde(default)]
            nodes: Each<Node>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Node {
            full_path: String,
            user_permissions: May,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct May {
            push_code: bool,
        }
        let unsure = projects.iter().filter(|project| project.level() < DEVELOPER);
        let ids: Vec<String> = unsure.filter_map(|project| project.id).map(|id| format!("gid://gitlab/Project/{id}")).collect();
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        match self.api.graphql::<Data>(MAY_PUSH, json!({ "ids": ids })).await {
            Ok(answer) => {
                let nodes = answer.data.projects.map(|list| list.nodes.0).unwrap_or_default();
                Ok(nodes.into_iter().map(|node| (node.full_path, node.user_permissions.push_code)).collect())
            }
            // A server that doesn't tell. The list is worth more than this.
            Err(failure) if matches!(failure.kind, FailureKind::NotFound | FailureKind::NoPermission | FailureKind::Unknown) => {
                Ok(HashMap::new())
            }
            Err(failure) => Err(failure),
        }
    }

    /// Reads one project, and who may push to it.
    async fn whole(&self, project: Project) -> Result<Option<RemoteRepository>, Failure> {
        let may_push = self.who_may_push(std::slice::from_ref(&project)).await?;
        Ok(self.read_project(project, &may_push))
    }

    fn read_project(&self, project: Project, may_push: &HashMap<String, bool>) -> Option<RemoteRepository> {
        let host = &self.api.account.id.host;
        let (owner, name) = project.path_with_namespace.rsplit_once('/')?;
        // Where it is told nowhere, a push may be tried: the server refuses it if it has to, and nobody is led to a fork without need.
        let can_push = project.level() >= DEVELOPER || may_push.get(&project.path_with_namespace).copied().unwrap_or(true);
        Some(RemoteRepository {
            owner: owner.to_owned(),
            name: name.to_owned(),
            description: project.description.unwrap_or_default(),
            visibility: match project.visibility.as_deref() {
                Some("public") => Visibility::Public,
                Some("internal") => Visibility::Internal,
                _ => Visibility::Private,
            },
            default_branch: branch(project.default_branch.as_deref()).filter(|_| project.empty_repo != Some(true)),
            is_empty: project.empty_repo,
            https: https_address(host, project.http_url_to_repo.as_deref(), &format!("{}.git", project.path_with_namespace))?,
            ssh: self.api.ssh(project.ssh_url_to_repo.as_deref()),
            page: own(host, project.web_url.as_deref()).unwrap_or_else(|| self.page_of(&project.path_with_namespace, "")),
            parent: project.forked_from_project.map(|parent| parent.path_with_namespace),
            can_push,
            archived: project.archived,
            key: project.path_with_namespace,
        })
    }

    async fn groups_from(&self, level: u64) -> Result<Vec<Group>, Failure> {
        let level = level.to_string();
        let url = self.api.url(&["groups"], &[("min_access_level", level.as_str()), ("per_page", "100")]);
        Ok(self.api.whole_list(url, 10).await?.items)
    }

    async fn find_owners(&self) -> Result<Vec<Owner>, Failure> {
        let me = &self.api.account;
        let mut all = vec![Owner { key: ME.to_owned(), name: me.name.clone(), kind: OwnerKind::User, is_public: false }];
        let groups = self.groups_from(DEVELOPER).await?;
        // The list doesn't say what the user is in each group. So it is asked again, but only for the levels some group wants.
        let mut allowed: Vec<(&str, Vec<u64>)> = Vec::new();
        for (word, level) in [("maintainer", MAINTAINER), ("owner", OWNER)] {
            if groups.iter().any(|group| group.project_creation_level.as_deref() == Some(word)) {
                allowed.push((word, self.groups_from(level).await?.into_iter().map(|group| group.id).collect()));
            }
        }
        all.extend(
            groups
                .into_iter()
                .filter(|group| match group.project_creation_level.as_deref() {
                    None | Some("developer") => true,
                    // `noone`, `administrator`, and what isn't known, are in no list.
                    Some(word) => allowed.iter().any(|(own, ids)| *own == word && ids.contains(&group.id)),
                })
                .map(|group| Owner {
                    key: format!("{GROUP}{}", group.id),
                    name: group.full_name.filter(|name| !name.is_empty()).unwrap_or(group.full_path),
                    kind: OwnerKind::Group,
                    is_public: false,
                }),
        );
        Ok(all)
    }

    /// The number of a group's place. None is the user's own.
    fn namespace(key: &str) -> Result<Option<u64>, Failure> {
        if key == ME {
            return Ok(None);
        }
        let id = key.strip_prefix(GROUP).and_then(|id| id.parse().ok());
        id.map(Some).ok_or_else(|| Failure::with_details(FailureKind::NotFound, "There is no such group."))
    }

    async fn make(&self, new: &NewRepository) -> Result<RemoteRepository, Failure> {
        let mut body = json!({
            "name": new.name,
            "description": new.description,
            "visibility": match new.visibility {
                Visibility::Public => "public",
                Visibility::Internal => "internal",
                Visibility::Private => "private",
            },
        });
        if let Some(id) = Self::namespace(&new.owner)? {
            body["namespace_id"] = json!(id);
        }
        let ask = Ask::post(self.api.url(&["projects"], &[]), &body);
        let made: Project = self.api.json(ask).await.map_err(|refusal| when_made(refusal, &new.name))?;
        let made = self.made(made).ok_or_else(|| unexpected("the new project has no path"))?;
        Ok(RemoteRepository { default_branch: None, is_empty: Some(true), ..made })
    }

    /// Who made a project may push to it. The answer to that call doesn't say so.
    fn made(&self, project: Project) -> Option<RemoteRepository> {
        self.read_project(project, &HashMap::new()).map(|made| RemoteRepository { can_push: true, ..made })
    }

    async fn copy(&self, repository: &RemoteRepository, to: Option<&Owner>) -> Result<RemoteRepository, Failure> {
        let body = match to.map(|to| Self::namespace(&to.key)).transpose()?.flatten() {
            Some(id) => json!({ "namespace_id": id }),
            None => json!({}),
        };
        let ask = Ask::post(self.project_url(&repository.key, &["fork"], &[]), &body);
        let made: Project = self.api.json(ask).await.map_err(|refusal| when_made(refusal, &repository.name))?;
        let key = made.path_with_namespace;
        let key = key.as_str();
        until_ready(self.api.network(), || async move {
            let project = self.project(key).await?;
            // docs.gitlab.com/api/project_import_export, "Import status": none, scheduled, started, finished, failed.
            match project.import_status.as_deref() {
                Some("scheduled" | "started") => Ok(None),
                Some("failed") => {
                    let words = project.import_error.unwrap_or_default();
                    Err(Failure::with_details(FailureKind::Unknown, crate::text::cleaned(&words, None)))
                }
                _ => self.made(project).map(Some).ok_or_else(|| unexpected("the fork has no path")),
            }
        })
        .await
    }

    async fn find_issues(&self, repository: &RemoteRepository, words: &str) -> Result<Vec<Issue>, Failure> {
        #[derive(Deserialize)]
        struct Found {
            iid: u64,
            title: String,
        }
        let list = |query: Vec<(&str, &str)>| {
            let mut all = vec![("state", "opened"), ("order_by", "updated_at"), ("per_page", "30")];
            all.extend(query);
            Ask::get(self.project_url(&repository.key, &["issues"], &all))
        };
        let words = words.trim();
        let number = words.trim_start_matches('#').parse::<u32>().ok().filter(|number| *number > 0).map(|number| number.to_string());
        let mut found: Vec<Found> = Vec::new();
        if let Some(number) = &number {
            found.extend(self.api.list::<Found>(list(vec![("iids[]", number.as_str())])).await?.0.0);
        }
        if words.is_empty() {
            found.extend(self.api.list::<Found>(list(Vec::new())).await?.0.0);
        } else {
            found.extend(self.api.list::<Found>(list(vec![("search", words), ("in", "title")])).await?.0.0);
        }
        let mut all: Vec<Issue> = Vec::new();
        for issue in found {
            if all.iter().all(|other| other.number != issue.iid) {
                all.push(Issue { number: issue.iid, title: issue.title });
            }
        }
        Ok(all)
    }

    async fn find_people(&self, repository: &RemoteRepository, words: &str) -> Result<Vec<Mention>, Failure> {
        let words = words.trim().trim_start_matches('@');
        let mut query = vec![("per_page", "50")];
        if !words.is_empty() {
            query.push(("search", words));
        }
        let (people, _) = self.api.list::<User>(Ask::get(self.project_url(&repository.key, &["users"], &query))).await?;
        Ok(people
            .0
            .into_iter()
            .map(|user| Mention {
                name: user.name.filter(|name| !name.is_empty()).unwrap_or_else(|| user.username.clone()),
                avatar: picture::address(&self.api.account, user.avatar_url.as_deref()),
                login: user.username,
                // The private address of others is not told, and its form differs from server to server.
                email: None,
            })
            .collect())
    }
}

impl Service for GitLab {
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
        // docs.gitlab.com/user/gitlab_com, "Alternative SSH port"
        self.api.knows(address, if self.api.account.id.host.as_str() == "gitlab.com" { &["altssh.gitlab.com"] } else { &[] })
    }

    fn repositories<'a>(&'a self, after: Option<&'a Mark>) -> Answer<'a, Page<RemoteRepository>> {
        Box::pin(async move {
            // Pages by key are the only ones without an end at fifty thousand, and `id` is the order that every version has for them.
            let query = [("membership", "true"), ("pagination", "keyset"), ("order_by", "id"), ("sort", "desc"), ("per_page", "100")];
            let url = after.and_then(Mark::url).cloned().unwrap_or_else(|| self.api.url(&["projects"], &query));
            let (projects, next) = self.api.list::<Project>(Ask::polled(url)).await?;
            let may_push = self.who_may_push(&projects.0).await?;
            Ok(Page::of(projects, |project| self.read_project(project, &may_push), next.map(|url| Mark(Next::At(url)))))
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
            let project = self.project(&self.api.parts(address)?.join("/")).await?;
            self.whole(project).await?.ok_or_else(|| unexpected("the project has no path"))
        })
    }

    fn fork<'a>(&'a self, repository: &'a RemoteRepository, to: Option<&'a Owner>) -> Answer<'a, RemoteRepository> {
        Box::pin(self.copy(repository, to))
    }

    fn default_branch<'a>(&'a self, repository: &'a RemoteRepository) -> Answer<'a, Option<BranchName>> {
        Box::pin(async move {
            let project = self.project(&repository.key).await?;
            Ok(branch(project.default_branch.as_deref()).filter(|_| project.empty_repo != Some(true)))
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
        // docs.gitlab.com/user/project/merge_requests/merge_request_troubleshooting, "Check out merge requests locally through the `head` ref"
        RefName::new(format!("refs/merge-requests/{}/head", pull_request.number)).ok().map(Source::Ref)
    }

    fn new_pull_request_page(&self, repository: &RemoteRepository, new: &NewPullRequest) -> String {
        // A merge request is begun at the project it comes from.
        let key = new.from_fork.as_ref().map_or_else(|| repository.key.clone(), |fork| format!("{}/{}", fork.owner, fork.name));
        let name = |branch: &BranchName| encoded(branch.as_bytes(), false);
        let query = format!("merge_request%5Bsource_branch%5D={}&merge_request%5Btarget_branch%5D={}", name(&new.from), name(&new.into));
        self.page_of(&key, &format!("/-/merge_requests/new?{query}"))
    }

    fn checks<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Checks> {
        Box::pin(self.checks_of(repository, commit))
    }

    fn run_again<'a>(&'a self, repository: &'a RemoteRepository, check: &'a Check) -> Answer<'a, ()> {
        Box::pin(self.retry(repository, check))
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
            Place::Branch(branch) => format!("/-/tree/{}", name(branch)),
            Place::Commit(commit) => format!("/-/commit/{commit}"),
            Place::Comparison { into, from } => format!("/-/compare/{}...{}", name(into), name(from)),
            Place::NewIssue => "/-/issues/new".to_owned(),
        };
        Some(self.page_of(&repository.key, &rest))
    }

    fn permissions_page(&self) -> String {
        // docs.gitlab.com/integration/oauth_provider, "View all authorized applications"; the address is that of GitLab's own `config/routes`.
        format!("{}/-/user_settings/applications", self.api.web())
    }

    fn author_picture<'a>(&'a self, repository: &'a RemoteRepository, commit: &'a ObjectId) -> Answer<'a, Option<String>> {
        #[derive(Deserialize)]
        struct Commit {
            author_email: Option<String>,
        }
        #[derive(Deserialize)]
        struct Avatar {
            avatar_url: Option<String>,
        }
        Box::pin(async move {
            let url = self.project_url(&repository.key, &["repository", "commits", commit.as_str()], &[]);
            let commit: Commit = self.api.json(Ask::get(url)).await?;
            let Some(email) = commit.author_email.filter(|email| !email.is_empty()) else { return Ok(None) };
            let url = self.api.url(&["avatar"], &[("email", email.as_str()), ("size", "96")]);
            let avatar: Avatar = self.api.json(Ask::get(url)).await?;
            // Without a picture of its own GitLab names Gravatar.
            Ok(picture::address(&self.api.account, avatar.avatar_url.as_deref()))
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
    fn places_are_told_apart() {
        assert_eq!(GitLab::namespace("user"), Ok(None));
        assert_eq!(GitLab::namespace("group:42"), Ok(Some(42)));
        for key in ["", "42", "group:", "group:x", "group:-1"] {
            assert_eq!(GitLab::namespace(key).unwrap_err().kind, FailureKind::NotFound, "{key}");
        }
    }
}
