//! Merge requests and what is said at them.

use std::time::SystemTime;

use asya_for_git_model::{
    BranchName, Comment, Failure, FailureKind, ObjectId, PullRequest, PullRequestState, RemoteAddress, RemoteRepository, Review,
    ReviewVerdict,
};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{GitLab, User, checks::pipeline_state};
use crate::{
    Mark, Page, Talk,
    api::{Ask, Partly, if_told},
    links::own,
    page::Place as Next,
    reading::{Each, branch, branch_text, commit, unexpected},
    time::When,
};

const FIELDS: &str =
    "iid title description author { username } createdAt updatedAt state draft sourceBranch targetBranch diffHeadSha webUrl
    sourceProjectId targetProjectId sourceProject { httpUrlToRepo } headPipeline { status }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Merge {
    iid: String,
    title: String,
    description: Option<String>,
    author: Option<User>,
    #[serde(default)]
    created_at: When,
    #[serde(default)]
    updated_at: When,
    state: String,
    #[serde(default)]
    draft: bool,
    source_branch: String,
    target_branch: String,
    /// Not there yet for a moment after it was opened.
    diff_head_sha: Option<String>,
    web_url: Option<String>,
    source_project_id: Option<u64>,
    target_project_id: Option<u64>,
    source_project: Option<Source>,
    head_pipeline: Option<Pipeline>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Source {
    http_url_to_repo: Option<String>,
}

#[derive(Deserialize)]
struct Pipeline {
    status: String,
}

/// Somebody whose account is gone is `ghost` at GitLab too.
fn login(user: Option<User>) -> String {
    user.map_or_else(|| "ghost".to_owned(), |user| user.username)
}

impl GitLab {
    /// Asks about one project. An error beside the answer belongs to whatever is `null` in it.
    async fn about<T: DeserializeOwned>(&self, query: &str, variables: Value) -> Result<Partly<T>, Failure> {
        #[derive(Deserialize)]
        struct Within<T> {
            project: Option<T>,
        }
        let Partly { data, failure } = self.api.graphql::<Within<T>>(query, variables).await?;
        match (data.project, failure) {
            (Some(data), failure) => Ok(Partly { data, failure }),
            // A project that isn't there, or that this account may not see, is `null` without an error.
            (None, failure) => Err(failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound))),
        }
    }

    pub(super) async fn open_ones(
        &self,
        repository: &RemoteRepository,
        from: Option<&BranchName>,
        after: Option<&str>,
    ) -> Result<Page<PullRequest>, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            /// `null` without an error where merge requests are switched off.
            merge_requests: Option<List>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct List {
            #[serde(default)]
            page_info: PageInfo,
            #[serde(default)]
            nodes: Each<Merge>,
        }
        #[derive(Deserialize, Default)]
        #[serde(rename_all = "camelCase", default)]
        struct PageInfo {
            has_next_page: bool,
            end_cursor: Option<String>,
        }
        let (variable, argument) = if from.is_some() { (", $from: [String!]", ", sourceBranches: $from") } else { ("", "") };
        let query = format!(
            "query($path: ID!, $after: String{variable}) {{ project(fullPath: $path) {{
            mergeRequests(state: opened, first: 50, after: $after, sort: UPDATED_DESC{argument}) {{
            pageInfo {{ hasNextPage endCursor }} nodes {{ {FIELDS} }} }} }} }}"
        );
        let mut variables = json!({ "path": repository.key, "after": after });
        if let Some(from) = from {
            variables["from"] = json!([branch_text(from)?]);
        }
        let Partly { data, failure } = self.about::<Data>(&query, variables).await?;
        let Some(List { page_info, nodes: Each(nodes, mut left_out) }) = data.merge_requests else {
            return failure.map_or_else(|| Ok(Page::last(Vec::new())), Err);
        };
        let mut items = Vec::new();
        for merge in nodes {
            match self.read_merge(repository, merge).await? {
                Some(merge) => items.push(merge),
                None => left_out += 1,
            }
        }
        let next = page_info.end_cursor.filter(|_| page_info.has_next_page).map(|cursor| Mark(Next::Cursor(cursor)));
        Ok(Page { items, next, left_out })
    }

    pub(super) async fn by_number(&self, repository: &RemoteRepository, number: u64) -> Result<PullRequest, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            merge_request: Option<Merge>,
        }
        let query =
            format!("query($path: ID!, $number: String!) {{ project(fullPath: $path) {{ mergeRequest(iid: $number) {{ {FIELDS} }} }} }}");
        let Partly { data, failure } = self.about::<Data>(&query, json!({ "path": repository.key, "number": number.to_string() })).await?;
        let merge = data.merge_request.ok_or_else(|| failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound)))?;
        self.read_merge(repository, merge)
            .await?
            .ok_or_else(|| unexpected("it doesn't tell a branch or the newest commit of the merge request, which may take a moment"))
    }

    /// The newest commit of a branch, for a merge request that is so new that it doesn't tell its own.
    async fn head_of(&self, merge: &Merge) -> Result<Option<ObjectId>, Failure> {
        #[derive(Deserialize)]
        struct Branch {
            commit: Newest,
        }
        #[derive(Deserialize)]
        struct Newest {
            id: String,
        }
        let is_open = !matches!(merge.state.as_str(), "merged" | "closed");
        let Some(project) = merge.source_project_id.filter(|_| is_open) else { return Ok(None) };
        let url = self.project_url(&project.to_string(), &["repository", "branches", &merge.source_branch], &[]);
        let branch: Option<Branch> = if_told(self.api.json(Ask::get(url)).await)?;
        Ok(branch.and_then(|branch| commit(Some(&branch.commit.id))))
    }

    /// None if a branch or the newest commit isn't told.
    async fn read_merge(&self, repository: &RemoteRepository, merge: Merge) -> Result<Option<PullRequest>, Failure> {
        let head = match commit(merge.diff_head_sha.as_deref()) {
            Some(head) => Some(head),
            None => self.head_of(&merge).await?,
        };
        Ok(head.and_then(|head| self.with_head(repository, merge, head)))
    }

    fn with_head(&self, repository: &RemoteRepository, merge: Merge, head: ObjectId) -> Option<PullRequest> {
        let host = &self.api.account.id.host;
        let number = merge.iid.parse().ok()?;
        let from_fork = merge.source_project_id.is_none() || merge.source_project_id != merge.target_project_id;
        let address = merge.source_project.and_then(|project| project.http_url_to_repo).filter(|_| from_fork);
        Some(PullRequest {
            number,
            title: merge.title,
            body: merge.description.unwrap_or_default(),
            author: login(merge.author),
            opened: merge.created_at.or_long_ago(),
            updated: merge.updated_at.or_long_ago(),
            state: match merge.state.as_str() {
                "merged" => PullRequestState::Merged,
                "closed" => PullRequestState::Closed,
                _ if merge.draft => PullRequestState::Draft,
                // `locked` is one that is being merged at this moment.
                _ => PullRequestState::Open,
            },
            into: branch(Some(&merge.target_branch))?,
            from: branch(Some(&merge.source_branch))?,
            head,
            from_repository: address.and_then(|address| RemoteAddress::parse(&address).ok()).filter(|address| host.owns(address)),
            from_fork,
            page: own(host, merge.web_url.as_deref()).unwrap_or_else(|| self.merge_page(repository, number)),
            checks: merge.head_pipeline.map(|pipeline| pipeline_state(&pipeline.status)),
        })
    }

    fn merge_page(&self, repository: &RemoteRepository, number: u64) -> String {
        self.page_of(&repository.key, &format!("/-/merge_requests/{number}"))
    }

    pub(super) async fn said(&self, repository: &RemoteRepository, number: u64, since: SystemTime) -> Result<Talk, Failure> {
        #[derive(Deserialize)]
        struct Note {
            id: u64,
            #[serde(default)]
            body: String,
            author: Option<User>,
            #[serde(default)]
            created_at: When,
            #[serde(default)]
            system: bool,
        }
        #[derive(Deserialize)]
        struct Approvals {
            #[serde(default)]
            approved_by: Each<Approval>,
        }
        #[derive(Deserialize)]
        struct Approval {
            user: Option<User>,
            #[serde(default)]
            approved_at: When,
        }
        #[derive(Deserialize)]
        struct Reviewer {
            user: Option<User>,
            state: Option<String>,
        }
        let at = number.to_string();
        let page = self.merge_page(repository, number);
        let url = |rest: &str, query: &[(&str, &str)]| self.project_url(&repository.key, &["merge_requests", &at, rest], query);
        let mut talk = Talk::default();
        // `activity_filter` spares pages full of "changed the description"; a version that doesn't know it ignores it.
        let query = [("activity_filter", "only_comments"), ("sort", "desc"), ("order_by", "created_at"), ("per_page", "100")];
        let mut next = Some(url("notes", &query));
        for _ in 0..10 {
            let Some(at) = next else { break };
            let (notes, more) = self.api.list::<Note>(Ask::polled(at)).await?;
            let notes = notes.0;
            next = more.filter(|_| notes.last().is_some_and(|note| note.created_at.or_long_ago() >= since));
            talk.comments.extend(notes.into_iter().filter(|note| !note.system).map(|note| Comment {
                key: format!("note:{}", note.id),
                author: login(note.author),
                body: note.body,
                time: note.created_at.or_long_ago(),
                page: format!("{page}#note_{}", note.id),
            }));
        }
        // What has no time of its own is told every time; the key says whether it is new.
        let review =
            |key: String, author: String, verdict, time| Review { key, author, verdict, body: String::new(), time, page: page.clone() };
        let approvals: Option<Approvals> = if_told(self.api.json(Ask::polled(url("approvals", &[]))).await)?;
        for approval in approvals.map(|approvals| approvals.approved_by.0).unwrap_or_default() {
            let author = login(approval.user);
            let key = match approval.approved_at.0 {
                Some(time) => format!("approval:{author}:{}", crate::time::write(time)),
                None => format!("approval:{author}"),
            };
            talk.reviews.push(review(key, author, ReviewVerdict::Approved, approval.approved_at.0));
        }
        let reviewers: Option<Each<Reviewer>> = if_told(self.api.json(Ask::polled(url("reviewers", &[]))).await)?;
        for reviewer in reviewers.unwrap_or_default().0 {
            if reviewer.state.as_deref() == Some("requested_changes") {
                let author = login(reviewer.user);
                talk.reviews.push(review(format!("changes:{author}"), author, ReviewVerdict::ChangesRequested, None));
            }
        }
        Ok(talk.since(since))
    }
}
