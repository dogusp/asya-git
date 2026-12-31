//! Pull requests and what is said at them.

use std::{collections::HashMap, time::SystemTime};

use asya_for_git_model::{
    BranchName, CheckState, Comment, Failure, PullRequest, PullRequestState, RemoteRepository, Review, ReviewVerdict,
};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{DataCenter, Links, Repository, User, login};
use crate::{
    Mark, Page, Talk,
    api::{Ask, if_told},
    links::own,
    page::Place as Next,
    reading::{Each, branch, branch_text, commit, https_address, unexpected},
    time::When,
};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pull {
    id: u64,
    title: String,
    description: Option<String>,
    author: Option<Participant>,
    #[serde(default)]
    created_date: When,
    #[serde(default)]
    updated_date: When,
    state: String,
    #[serde(default)]
    draft: bool,
    from_ref: End,
    to_ref: End,
    links: Option<Links>,
}

#[derive(Deserialize)]
struct Participant {
    user: Option<User>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct End {
    id: String,
    latest_commit: String,
    repository: Option<Repository>,
}

/// How many builds of a commit stand how.
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Stats {
    successful: u64,
    in_progress: u64,
    cancelled: u64,
    failed: u64,
    unknown: u64,
}

impl Stats {
    fn word(&self) -> Option<CheckState> {
        let all = [
            (self.successful, CheckState::Passed),
            (self.unknown, CheckState::Skipped),
            (self.in_progress, CheckState::Running),
            (self.cancelled, CheckState::Cancelled),
            (self.failed, CheckState::Failed),
        ];
        CheckState::all(all.into_iter().filter(|(count, _)| *count > 0).map(|(_, state)| state))
    }
}

impl DataCenter {
    pub(super) async fn open_ones(
        &self,
        repository: &RemoteRepository,
        from: Option<&BranchName>,
        after: Option<&Mark>,
    ) -> Result<Page<PullRequest>, Failure> {
        let start = if let Some(Mark(Next::Start(start, _))) = after { *start } else { 0 };
        let from = from.map(|from| branch_text(from).map(|from| format!("refs/heads/{from}"))).transpose()?;
        let url = self.repo_url(&repository.key, &["pull-requests"], &[("state", "OPEN"), ("order", "NEWEST"), ("limit", "100")])?;
        let (Each(mut pulls, lost), next) = self.paged::<Pull>(url, start).await?;
        // `at` means the branch it goes into here; that of where it comes from would leave out the forks.
        if let Some(from) = &from {
            pulls.retain(|pull| pull.from_ref.id == *from);
        }
        let next = next.map(|next| Mark(Next::Start(next, None)));
        let mut page = Page::of(Each(pulls, lost), |pull| self.read_pull(repository, pull), next);
        page.items = self.with_checks(page.items).await?;
        Ok(page)
    }

    pub(super) async fn by_number(&self, repository: &RemoteRepository, number: u64) -> Result<PullRequest, Failure> {
        let url = self.repo_url(&repository.key, &["pull-requests", &number.to_string()], &[])?;
        let pull: Pull = self.api.json(Ask::polled(url)).await?;
        let pull = self.read_pull(repository, pull);
        let mut all = self.with_checks(pull.into_iter().collect()).await?;
        all.pop().ok_or_else(|| unexpected("a branch or commit of the pull request can't be read"))
    }

    /// Adds the checks in a word, all with one question.
    async fn with_checks(&self, mut pulls: Vec<PullRequest>) -> Result<Vec<PullRequest>, Failure> {
        if pulls.is_empty() {
            return Ok(pulls);
        }
        let commits: Vec<&str> = pulls.iter().map(|pull| pull.head.as_str()).collect();
        let ask = Ask::question(self.api.url(&["build-status", "latest", "commits", "stats"], &[]), &json!(commits));
        // Commits without builds are not in the answer.
        let stats: HashMap<String, Value> = if_told(self.api.json(ask).await)?.unwrap_or_default();
        for pull in &mut pulls {
            let stats = stats.get(pull.head.as_str()).and_then(|stats| Stats::deserialize(stats).ok());
            pull.checks = stats.as_ref().and_then(Stats::word);
        }
        Ok(pulls)
    }

    fn read_pull(&self, repository: &RemoteRepository, pull: Pull) -> Option<PullRequest> {
        let host = &self.api.account.id.host;
        let source = pull.from_ref.repository.map(|it| (format!("{}/{}", it.project.key, it.slug), it.links.unwrap_or_default()));
        let from_fork = source.as_ref().is_none_or(|(key, _)| *key != repository.key);
        let address = source
            .filter(|_| from_fork)
            .and_then(|(key, links)| https_address(host, links.clone_address("http"), &format!("scm/{}.git", key.to_lowercase())));
        Some(PullRequest {
            number: pull.id,
            title: pull.title,
            body: pull.description.unwrap_or_default(),
            author: login(pull.author.and_then(|author| author.user)),
            opened: pull.created_date.or_long_ago(),
            updated: pull.updated_date.or_long_ago(),
            state: match pull.state.as_str() {
                "MERGED" => PullRequestState::Merged,
                "DECLINED" => PullRequestState::Closed,
                _ if pull.draft => PullRequestState::Draft,
                _ => PullRequestState::Open,
            },
            into: branch(Some(&pull.to_ref.id))?,
            from: branch(Some(&pull.from_ref.id))?,
            head: commit(Some(&pull.from_ref.latest_commit))?,
            from_repository: address,
            from_fork,
            page: own(host, pull.links.as_ref().and_then(Links::page)).unwrap_or_else(|| self.pull_page(repository, pull.id)),
            checks: None,
        })
    }

    fn pull_page(&self, repository: &RemoteRepository, number: u64) -> String {
        self.page_of(&repository.key, &format!("/pull-requests/{number}"))
    }

    pub(super) async fn said(&self, repository: &RemoteRepository, number: u64, since: SystemTime) -> Result<Talk, Failure> {
        #[derive(Deserialize)]
        #[serde(rename_all = "camelCase")]
        struct Activity {
            id: u64,
            action: String,
            #[serde(default)]
            created_date: When,
            user: Option<User>,
            comment: Option<Value>,
        }
        let page = self.pull_page(repository, number);
        let url = self.repo_url(&repository.key, &["pull-requests", &number.to_string(), "activities"], &[("limit", "100")])?;
        let mut talk = Talk::default();
        // All of them: an answer to an old comment stands inside of that one.
        for activity in self.all::<Activity>(url, 5).await?.items {
            let verdict = match activity.action.as_str() {
                "APPROVED" => ReviewVerdict::Approved,
                // "Needs work".
                "REVIEWED" => ReviewVerdict::ChangesRequested,
                "COMMENTED" => {
                    if let Some(comment) = activity.comment {
                        add_comments(&mut talk.comments, comment, &page);
                    }
                    continue;
                }
                _ => continue,
            };
            talk.reviews.push(Review {
                key: format!("activity:{}", activity.id),
                author: login(activity.user),
                verdict,
                body: String::new(),
                time: activity.created_date.0,
                page: page.clone(),
            });
        }
        Ok(talk.since(since))
    }
}

/// Adds a comment and all answers to it.
fn add_comments(all: &mut Vec<Comment>, comment: Value, page: &str) {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Said {
        id: u64,
        #[serde(default)]
        text: String,
        author: Option<User>,
        #[serde(default)]
        created_date: When,
        /// Part of a review that wasn't sent yet.
        #[serde(default)]
        pending: bool,
        #[serde(default)]
        comments: Each<Value>,
    }
    // A list and not a call of itself: a stranger decides how deep it goes.
    let mut waiting = vec![comment];
    while let Some(comment) = waiting.pop() {
        let Ok(said) = serde_json::from_value::<Said>(comment) else { continue };
        waiting.extend(said.comments.0);
        if !said.pending {
            all.push(Comment {
                key: format!("comment:{}", said.id),
                author: login(said.author),
                body: said.text,
                time: said.created_date.or_long_ago(),
                page: page.to_owned(),
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_worst_build_counts() {
        let word = |value| serde_json::from_value::<Stats>(value).unwrap().word();
        assert_eq!(word(json!({ "successful": 3, "failed": 0, "inProgress": 1 })), Some(CheckState::Running));
        assert_eq!(word(json!({ "successful": 3, "failed": 1, "inProgress": 1 })), Some(CheckState::Failed));
        assert_eq!(word(json!({ "successful": 3, "failed": 0 })), Some(CheckState::Passed));
        assert_eq!(word(json!({ "successful": 0 })), None);
    }

    #[test]
    fn answers_inside_of_answers_are_found() {
        let comment = |id: u64, inner: Value| json!({ "id": id, "text": "x", "createdDate": 1000, "comments": inner });
        let mut all = Vec::new();
        add_comments(&mut all, comment(1, json!([comment(2, json!([comment(3, Value::Null)])), { "id": "broken" }])), "page");
        let mut keys: Vec<_> = all.into_iter().map(|comment| comment.key).collect();
        keys.sort();
        assert_eq!(keys, ["comment:1", "comment:2", "comment:3"]);
    }
}
