//! Pull requests and what is said at them.

use std::{sync::PoisonError, time::SystemTime};

use asya_for_git_model::{
    BranchName, CheckState, Comment, Failure, ObjectId, PullRequest, PullRequestState, RemoteAddress, RemoteRepository, Review,
    ReviewVerdict,
};
use futures_util::future::join_all;
use serde::Deserialize;

use super::{Bitbucket, Links, Named, Parent, User, checks::status_state, login, quoted};
use crate::{
    Mark, Page, Talk,
    api::{Ask, if_told},
    links::own,
    page::Place as Next,
    reading::{Each, branch, branch_text, commit, unexpected},
    time::{self, When},
};

/// The most whole names of commits that are kept.
const WHOLE: usize = 1000;

#[derive(Deserialize)]
struct Pull {
    id: u64,
    title: String,
    summary: Option<Words>,
    author: Option<User>,
    #[serde(default)]
    created_on: When,
    #[serde(default)]
    updated_on: When,
    state: String,
    #[serde(default)]
    draft: bool,
    source: End,
    destination: End,
    links: Option<Links>,
    #[serde(default)]
    participants: Each<Participant>,
}

#[derive(Deserialize)]
struct Words {
    raw: Option<String>,
}

#[derive(Deserialize)]
struct End {
    /// None when it was deleted.
    repository: Option<Parent>,
    branch: Named,
    commit: Option<Hash>,
}

#[derive(Deserialize)]
struct Hash {
    hash: String,
}

#[derive(Deserialize)]
struct Participant {
    user: Option<User>,
    state: Option<String>,
    #[serde(default)]
    participated_on: When,
}

#[derive(Deserialize)]
struct Status {
    state: String,
}

impl Bitbucket {
    pub(super) async fn open_ones(
        &self,
        repository: &RemoteRepository,
        from: Option<&BranchName>,
        after: Option<&Mark>,
    ) -> Result<Page<PullRequest>, Failure> {
        let url = if let Some(url) = after.and_then(Mark::url) {
            url.clone()
        } else {
            let filter =
                from.map(|from| branch_text(from).map(|from| format!("state = \"OPEN\" AND source.branch.name = {}", quoted(from))));
            let filter = filter.transpose()?;
            // Each of them costs up to two more calls of a thousand in an hour.
            let mut query = vec![("state", "OPEN"), ("pagelen", "25"), ("sort", "-updated_on")];
            query.extend(filter.as_deref().map(|filter| ("q", filter)));
            self.repo_url(&repository.key, &["pullrequests"], &query)?
        };
        let (Each(pulls, mut left_out), next) = self.paged::<Pull>(Ask::polled(url)).await?;
        let mut items = Vec::new();
        for pull in join_all(pulls.into_iter().map(|pull| self.read_pull(repository, pull))).await {
            match pull? {
                Some(pull) => items.push(pull),
                None => left_out += 1,
            }
        }
        Ok(Page { items, next: next.map(|url| Mark(Next::At(url))), left_out })
    }

    async fn pull(&self, repository: &RemoteRepository, number: u64) -> Result<Pull, Failure> {
        Ok(self.api.json(Ask::polled(self.repo_url(&repository.key, &["pullrequests", &number.to_string()], &[])?)).await?)
    }

    pub(super) async fn by_number(&self, repository: &RemoteRepository, number: u64) -> Result<PullRequest, Failure> {
        let pull = self.pull(repository, number).await?;
        let gone = || unexpected("it doesn't tell a branch or the newest commit of the pull request, which may have gone with its fork");
        self.read_pull(repository, pull).await?.ok_or_else(gone)
    }

    /// None if a branch can't be read, or the commit is found neither in the fork nor here.
    async fn read_pull(&self, repository: &RemoteRepository, pull: Pull) -> Result<Option<PullRequest>, Failure> {
        let host = &self.api.account.id.host;
        let source = pull.source.repository.map(|it| it.full_name);
        let (Some(into), Some(from)) = (branch(pull.destination.branch.name.as_deref()), branch(pull.source.branch.name.as_deref())) else {
            return Ok(None);
        };
        let Some(short) = pull.source.commit.map(|commit| commit.hash) else { return Ok(None) };
        let from_fork = source.as_ref().is_none_or(|source| *source != repository.key);
        let mut head = self.whole_commit(source.as_deref().unwrap_or(&repository.key), &short).await?;
        if head.is_none() && source.is_some() && from_fork {
            // The fork may be private or gone. What was proposed from it is known here too.
            head = self.whole_commit(&repository.key, &short).await?;
        }
        let Some(head) = head else { return Ok(None) };
        let address = source.filter(|_| from_fork).map(|source| format!("{}/{source}.git", self.api.web()));
        Ok(Some(PullRequest {
            number: pull.id,
            title: pull.title,
            body: pull.summary.and_then(|summary| summary.raw).unwrap_or_default(),
            author: login(pull.author.as_ref()),
            opened: pull.created_on.or_long_ago(),
            updated: pull.updated_on.or_long_ago(),
            state: match pull.state.as_str() {
                "MERGED" => PullRequestState::Merged,
                "DECLINED" | "SUPERSEDED" => PullRequestState::Closed,
                _ if pull.draft => PullRequestState::Draft,
                _ => PullRequestState::Open,
            },
            into,
            from,
            head,
            from_repository: address.and_then(|address| RemoteAddress::parse(&address).ok()).filter(|address| host.owns(address)),
            from_fork,
            page: own(host, pull.links.as_ref().and_then(Links::page)).unwrap_or_else(|| self.pull_page(repository, pull.id)),
            checks: self.word_for(repository, pull.id).await?,
        }))
    }

    fn pull_page(&self, repository: &RemoteRepository, number: u64) -> String {
        self.page_of(&repository.key, &format!("/pull-requests/{number}"))
    }

    /// All checks of a pull request in one word.
    async fn word_for(&self, repository: &RemoteRepository, number: u64) -> Result<Option<CheckState>, Failure> {
        let url = self.repo_url(&repository.key, &["pullrequests", &number.to_string(), "statuses"], &[("pagelen", "100")])?;
        let statuses = if_told(self.paged::<Status>(Ask::polled(url)).await)?;
        Ok(statuses.and_then(|(all, _)| CheckState::all(all.0.iter().map(|status| status_state(&status.state)))))
    }

    /// The whole name of a commit. A commit never gets another one, so it is asked for once.
    async fn whole_commit(&self, key: &str, short: &str) -> Result<Option<ObjectId>, Failure> {
        if let Some(whole) = commit(Some(short)) {
            return Ok(Some(whole));
        }
        let name = format!("{key}:{short}");
        let known = self.whole.lock().unwrap_or_else(PoisonError::into_inner).get(&name).cloned();
        if known.is_some() {
            return Ok(known);
        }
        let ask = Ask::get(self.repo_url(key, &["commit", short], &[("fields", "hash")])?);
        let whole = if_told(self.api.json::<Hash>(ask).await)?.and_then(|it| commit(Some(&it.hash)));
        if let Some(whole) = &whole {
            let mut all = self.whole.lock().unwrap_or_else(PoisonError::into_inner);
            if all.len() >= WHOLE {
                all.clear();
            }
            all.insert(name, whole.clone());
        }
        Ok(whole)
    }

    pub(super) async fn said(&self, repository: &RemoteRepository, number: u64, since: SystemTime) -> Result<Talk, Failure> {
        #[derive(Deserialize)]
        struct Said {
            id: u64,
            content: Option<Words>,
            user: Option<User>,
            #[serde(default)]
            created_on: When,
            #[serde(default)]
            deleted: bool,
            /// Part of a review that wasn't sent yet.
            #[serde(default)]
            pending: bool,
            links: Option<Links>,
        }
        let host = &self.api.account.id.host;
        let page = self.pull_page(repository, number);
        let mut talk = Talk::default();
        // The activity log has the verdicts too, but its form for a "no" is not documented, and it can't be filtered.
        for participant in self.pull(repository, number).await?.participants.0 {
            let author = login(participant.user.as_ref());
            let who = participant.user.and_then(|user| user.uuid).unwrap_or_else(|| author.clone());
            let (key, verdict, time) = match (participant.state.as_deref(), participant.participated_on.0) {
                // "For approvers, this is the time of their approval."
                (Some("approved"), Some(time)) => (format!("approved:{who}:{}", time::write(time)), ReviewVerdict::Approved, Some(time)),
                (Some("approved"), None) => (format!("approved:{who}"), ReviewVerdict::Approved, None),
                // For others that of their last comment.
                (Some("changes_requested"), _) => (format!("changes:{who}"), ReviewVerdict::ChangesRequested, None),
                _ => continue,
            };
            talk.reviews.push(Review { key, author, verdict, body: String::new(), time, page: page.clone() });
        }
        let filter = format!("created_on >= {}", time::write(since));
        let query = [("q", filter.as_str()), ("sort", "-created_on"), ("pagelen", "100")];
        let said =
            self.all::<Said>(self.repo_url(&repository.key, &["pullrequests", &number.to_string(), "comments"], &query)?, 10).await?;
        talk.comments.extend(said.items.into_iter().filter(|it| !it.deleted && !it.pending).map(|it| Comment {
            key: format!("comment:{}", it.id),
            author: login(it.user.as_ref()),
            body: it.content.and_then(|content| content.raw).unwrap_or_default(),
            time: it.created_on.or_long_ago(),
            page: own(host, it.links.as_ref().and_then(Links::page)).unwrap_or_else(|| page.clone()),
        }));
        Ok(talk.since(since))
    }
}
