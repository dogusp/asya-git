//! Pull requests and what is said at them.

use std::time::SystemTime;

use asya_for_git_model::{
    BranchName, Comment, Failure, FailureKind, PullRequest, PullRequestState, RemoteAddress, RemoteRepository, Review, ReviewVerdict,
};
use serde::Deserialize;
use serde_json::json;

use super::{GitHub, PageInfo, checks::status_state};
use crate::{
    Mark, Page, Talk,
    api::Partly,
    links::own,
    page::Place as Next,
    reading::{Each, branch, branch_text, commit, unexpected},
    time::When,
};

const FIELDS: &str =
    "number title body author { login } createdAt updatedAt state isDraft baseRefName headRefName headRefOid isCrossRepository url
    headRepository { url } statusCheckRollup { state }";

const SAID: &str = "query($owner: String!, $name: String!, $number: Int!, $comments: String, $reviews: String, $moreComments: Boolean!,
    $moreReviews: Boolean!) { repository(owner: $owner, name: $name) { pullRequest(number: $number) {
    comments(last: 50, before: $comments) @include(if: $moreComments) { pageInfo { hasPreviousPage startCursor }
        nodes { id author { login } body createdAt url } }
    reviews(last: 50, before: $reviews) @include(if: $moreReviews) { pageInfo { hasPreviousPage startCursor }
        nodes { id author { login } state body submittedAt url comments(first: 50) { nodes { id author { login } body createdAt url } } } } } } }";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    number: u64,
    title: String,
    #[serde(default)]
    body: Option<String>,
    author: Option<Actor>,
    #[serde(default)]
    created_at: When,
    #[serde(default)]
    updated_at: When,
    state: String,
    #[serde(default)]
    is_draft: bool,
    base_ref_name: String,
    head_ref_name: String,
    head_ref_oid: String,
    #[serde(default)]
    is_cross_repository: bool,
    url: Option<String>,
    head_repository: Option<Head>,
    status_check_rollup: Option<Rollup>,
}

#[derive(Deserialize)]
struct Actor {
    login: String,
}

#[derive(Deserialize)]
struct Head {
    url: Option<String>,
}

#[derive(Deserialize)]
struct Rollup {
    state: String,
}

/// Somebody whose account is gone is `ghost` at GitHub.
fn login(actor: Option<Actor>) -> String {
    actor.map_or_else(|| "ghost".to_owned(), |actor| actor.login)
}

impl GitHub {
    pub(super) async fn open_ones(
        &self,
        repository: &RemoteRepository,
        from: Option<&BranchName>,
        after: Option<&str>,
    ) -> Result<Page<PullRequest>, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            pull_requests: List,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct List {
            #[serde(default)]
            page_info: PageInfo,
            #[serde(default)]
            nodes: Each<Pull>,
        }
        // `null` for a branch would be a branch of no name.
        let (variable, argument) = if from.is_some() { (", $from: String!", ", headRefName: $from") } else { ("", "") };
        let query = format!(
            "query($owner: String!, $name: String!, $after: String{variable}) {{ repository(owner: $owner, name: $name) {{
            pullRequests(states: OPEN, first: 50, after: $after, orderBy: {{ field: UPDATED_AT, direction: DESC }}{argument}) {{
            pageInfo {{ hasNextPage endCursor }} nodes {{ {FIELDS} }} }} }} }}"
        );
        let mut variables = json!({ "after": after });
        if let Some(from) = from {
            variables["from"] = json!(branch_text(from)?);
        }
        let data: Data = self.about(repository, &query, variables).await?.data;
        let List { page_info, nodes } = data.pull_requests;
        Ok(Page::of(nodes, |pull| self.read_pull(repository, pull), page_info.next().map(|cursor| Mark(Next::Cursor(cursor)))))
    }

    pub(super) async fn by_number(&self, repository: &RemoteRepository, number: u64) -> Result<PullRequest, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            pull_request: Option<Pull>,
        }
        let query = format!(
            "query($owner: String!, $name: String!, $number: Int!) {{ repository(owner: $owner, name: $name) {{
            pullRequest(number: $number) {{ {FIELDS} }} }} }}"
        );
        let Partly { data, failure } = self.about::<Data>(repository, &query, json!({ "number": number })).await?;
        let Some(pull) = data.pull_request else {
            return Err(failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound)));
        };
        self.read_pull(repository, pull).ok_or_else(|| unexpected("a branch or commit of the pull request can't be read"))
    }

    fn read_pull(&self, repository: &RemoteRepository, pull: Pull) -> Option<PullRequest> {
        let host = &self.api.account.id.host;
        let from_repository = pull.head_repository.and_then(|head| head.url).filter(|_| pull.is_cross_repository);
        Some(PullRequest {
            number: pull.number,
            title: pull.title,
            body: pull.body.unwrap_or_default(),
            author: login(pull.author),
            opened: pull.created_at.or_long_ago(),
            updated: pull.updated_at.or_long_ago(),
            state: match pull.state.as_str() {
                "MERGED" => PullRequestState::Merged,
                "CLOSED" => PullRequestState::Closed,
                _ if pull.is_draft => PullRequestState::Draft,
                _ => PullRequestState::Open,
            },
            into: branch(Some(&pull.base_ref_name))?,
            from: branch(Some(&pull.head_ref_name))?,
            head: commit(Some(&pull.head_ref_oid))?,
            from_repository: from_repository
                .and_then(|url| RemoteAddress::parse(&format!("{url}.git")).ok())
                .filter(|address| host.owns(address)),
            from_fork: pull.is_cross_repository,
            page: own(host, pull.url.as_deref()).unwrap_or_else(|| self.page_of(&repository.key, &format!("/pull/{}", pull.number))),
            checks: pull.status_check_rollup.map(|rollup| status_state(&rollup.state)),
        })
    }

    pub(super) async fn said(&self, repository: &RemoteRepository, number: u64, since: SystemTime) -> Result<Talk, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Data {
            pull_request: Option<Said>,
        }
        #[derive(Deserialize, Default)]
        #[serde(default)]
        struct Said {
            comments: List<Words>,
            reviews: List<Told>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase", default, bound = "T: serde::de::DeserializeOwned")]
        struct List<T> {
            page_info: PageInfo,
            nodes: Each<T>,
        }
        impl<T> Default for List<T> {
            fn default() -> Self {
                Self { page_info: PageInfo::default(), nodes: Each::default() }
            }
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Words {
            id: String,
            author: Option<Actor>,
            #[serde(default)]
            body: String,
            #[serde(default)]
            created_at: When,
            url: Option<String>,
        }
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Told {
            id: String,
            author: Option<Actor>,
            state: String,
            #[serde(default)]
            body: String,
            #[serde(default)]
            submitted_at: When,
            url: Option<String>,
            #[serde(default)]
            comments: List<Words>,
        }
        let host = &self.api.account.id.host;
        let page_of =
            |url: Option<String>| own(host, url.as_deref()).unwrap_or_else(|| self.page_of(&repository.key, &format!("/pull/{number}")));
        let to_comment = |words: Words| Comment {
            key: words.id,
            author: login(words.author),
            body: words.body,
            time: words.created_at.or_long_ago(),
            page: page_of(words.url),
        };
        let mut talk = Talk::default();
        let (mut comments, mut reviews) = (None::<String>, None::<String>);
        let (mut more_comments, mut more_reviews) = (true, true);
        // From the newest back until it was said before `since`, or for five hundred of each.
        for _ in 0..10 {
            let variables = json!({ "number": number, "comments": comments, "reviews": reviews, "moreComments": more_comments,
                "moreReviews": more_reviews });
            let Partly { data, failure } = self.about::<Data>(repository, SAID, variables).await?;
            let Some(said) = data.pull_request else {
                return Err(failure.unwrap_or_else(|| Failure::new(FailureKind::NotFound)));
            };
            let is_old = |time: When| time.or_long_ago() < since;
            comments =
                said.comments.page_info.previous().filter(|_| !said.comments.nodes.0.first().is_some_and(|it| is_old(it.created_at)));
            reviews = said.reviews.page_info.previous().filter(|_| !said.reviews.nodes.0.first().is_some_and(|it| is_old(it.submitted_at)));
            talk.comments.extend(said.comments.nodes.0.into_iter().map(to_comment));
            for told in said.reviews.nodes.0 {
                talk.comments.extend(told.comments.nodes.0.into_iter().map(to_comment));
                let verdict = match told.state.as_str() {
                    "APPROVED" => ReviewVerdict::Approved,
                    "CHANGES_REQUESTED" => ReviewVerdict::ChangesRequested,
                    // A review without words of its own stands for its comments, which are there already.
                    "COMMENTED" if !told.body.trim().is_empty() => ReviewVerdict::Commented,
                    // `PENDING` is not sent yet, `DISMISSED` counts no longer.
                    _ => continue,
                };
                let (time, page) = (told.submitted_at.0, page_of(told.url));
                talk.reviews.push(Review { key: told.id, author: login(told.author), verdict, body: told.body, time, page });
            }
            (more_comments, more_reviews) = (comments.is_some(), reviews.is_some());
            if !more_comments && !more_reviews {
                break;
            }
        }
        Ok(talk.since(since))
    }
}
