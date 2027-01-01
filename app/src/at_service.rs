//! The pages of the open repository at its service, and the pull request of the branch that is checked out (docs/DESIGN.md §3, §4). Each opens in the
//! user's browser.

use std::sync::{Mutex, PoisonError};

use asya_for_git_core::{Action, BranchRow, Place, RemoteButton, Repo};
use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, PullRequest, RepositoryId, ServiceKind};

use crate::{
    commands::{CommandId, Handler, Table},
    desk, doing, notices, open, syncing,
};

/// What a pull request is asked for: after a push, a switch or another commit it can be another one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Spot {
    repository: RepositoryId,
    branch: BranchName,
    commit: Option<ObjectId>,
    is_there: bool,
    ahead: u32,
}

/// The pull request that was found for a place.
static HERE: Mutex<Option<(Spot, PullRequest)>> = Mutex::new(None);

/// Where the open repository stands, if a pull request can begin there.
pub(crate) fn spot(repo: &Repo) -> Option<Spot> {
    if repo.possible().why_not(Action::PullRequest).is_some() {
        return None;
    }
    let status = repo.status()?;
    let upstream = status.upstream.as_ref();
    Some(Spot {
        repository: repo.id(),
        branch: status.head.branch()?.clone(),
        commit: status.head.commit().cloned(),
        is_there: upstream.is_some_and(|upstream| upstream.exists),
        ahead: upstream.map_or(0, |upstream| upstream.ahead),
    })
}

/// Remembers what was found for `spot`.
pub(crate) fn keep(spot: Spot, request: Option<PullRequest>) {
    *HERE.lock().unwrap_or_else(PoisonError::into_inner) = request.map(|request| (spot, request));
}

/// The pull request of what is checked out now. A commit that was made since does not make it another one.
pub(crate) fn here(repo: &Repo) -> Option<PullRequest> {
    let branch = repo.branch()?;
    let here = HERE.lock().unwrap_or_else(PoisonError::into_inner);
    here.as_ref().filter(|(spot, _)| spot.repository == repo.id() && spot.branch == branch).map(|(_, request)| request.clone())
}

/// What the command is called: with a pull request it shows that one, and GitLab has its own word.
pub(crate) const fn title(service: ServiceKind, is_there: bool) -> &'static str {
    match (service, is_there) {
        (ServiceKind::GitLab, true) => "Show merge request",
        (ServiceKind::GitLab, false) => "Create merge request",
        (_, true) => "Show pull request",
        (_, false) => "Create pull request",
    }
}

/// "#12 Longer bow".
pub(crate) fn named(service: ServiceKind, request: &PullRequest) -> String {
    format!("{}{} {}", service.words().number, request.number, request.title)
}

/// The branch everything goes into, as the service calls it.
pub(crate) fn into(repo: &Repo) -> Option<BranchName> {
    target(&repo.known_branches()?.matching("").default?)
}

fn target(default: &BranchRow) -> Option<BranchName> {
    if let Some(upstream) = default.upstream.as_ref().filter(|upstream| upstream.exists) {
        return Some(upstream.branch.clone());
    }
    default.local.clone().or_else(|| {
        // Only at a remote: "origin/main", of which the service knows "main".
        let (_, name) = default.name.split_once('/')?;
        BranchName::new(name).ok()
    })
}

/// A page of the menus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Wanted {
    Repository,
    NewIssue,
    Branch,
    Comparison,
}

async fn address(repo: &Repo, wanted: Wanted) -> Result<Option<String>, Failure> {
    let nothing = || Failure::new(FailureKind::NotFound);
    // The branch can have another name there than here.
    let branch = || {
        let upstream = repo.status()?.upstream.as_ref().filter(|upstream| upstream.exists).map(|upstream| upstream.branch.clone());
        upstream.or_else(|| repo.branch())
    };
    match wanted {
        Wanted::Repository => repo.page(Place::Repository).await,
        Wanted::NewIssue => repo.page(Place::NewIssue).await,
        Wanted::Branch => repo.page(Place::Branch(&branch().ok_or_else(nothing)?)).await,
        Wanted::Comparison => {
            let (into, from) = into(repo).zip(branch()).ok_or_else(nothing)?;
            repo.page(Place::Comparison { into: &into, from: &from }).await
        }
    }
}

const NOT_OPENED: &str = "The page could not be opened.";

fn show(wanted: Wanted) {
    let Some(repo) = open::repo() else { return };
    notices::action_begins();
    desk::spawn(async move {
        match address(&repo, wanted).await {
            Ok(Some(page)) => open_page(&page, None).await,
            Ok(None) => notices::trouble(NOT_OPENED, "The service has no such page."),
            Err(failure) => notices::failed(NOT_OPENED, &failure, &[]),
        }
    });
}

/// Opens a page in the browser, and says if that did not work.
pub(crate) async fn open_page(page: &str, activation: Option<&str>) {
    let Some(core) = open::core() else { return };
    if let Err(failure) = core.open_page(page, activation).await {
        notices::failed(NOT_OPENED, &failure, &[]);
    }
}

/// Shows the pull request of the branch, or begins one at the service. What the remote does not have yet is sent first: without it the page would be
/// about another state, or about no branch at all.
fn pull_request() {
    let Some(repo) = open::repo() else { return };
    notices::action_begins();
    desk::spawn(async move {
        match repo.pull_request_here().await {
            Ok(Some(request)) => open_page(&request.page, None).await,
            Ok(None) => begin(repo),
            Err(failure) => notices::failed(NOT_OPENED, &failure, &[]),
        }
    });
}

fn begin(repo: Repo) {
    let waits = matches!(repo.remote_button(), Some(RemoteButton::PublishBranch(_) | RemoteButton::Push { .. }));
    match syncing::push(&repo).filter(|_| waits) {
        Some(command) => {
            let after = repo.clone();
            doing::run_then(repo, command, move |is_done| {
                if is_done {
                    desk::spawn(open_new(after));
                }
            });
        }
        None => {
            desk::spawn(open_new(repo));
        }
    }
}

async fn open_new(repo: Repo) {
    let Some(into) = into(&repo) else {
        notices::trouble(NOT_OPENED, "It is not known which branch is the default one. Fetch once, then it is.");
        return;
    };
    match repo.new_pull_request_page(&into).await {
        Ok(page) => open_page(&page, None).await,
        Err(failure) => notices::failed(NOT_OPENED, &failure, &[]),
    }
}

/// The commands that belong to the service.
pub(crate) fn add_to(table: &mut Table) {
    let does: [(CommandId, fn()); 5] = [
        (CommandId::ViewAtService, || show(Wanted::Repository)),
        (CommandId::CreateIssue, || show(Wanted::NewIssue)),
        (CommandId::BranchAtService, || show(Wanted::Branch)),
        (CommandId::CompareAtService, || show(Wanted::Comparison)),
        (CommandId::PullRequest, pull_request),
    ];
    for (id, what) in does {
        table.handle(id, Handler::does(what));
    }
}

#[cfg(test)]
mod tests {
    use std::time::SystemTime;

    use asya_for_git_model::{RefName, RemoteName, Upstream};

    use super::*;

    fn row(name: &str, local: Option<&str>, upstream: Option<(&str, bool)>) -> BranchRow {
        let branch = |name: &str| BranchName::new(name).unwrap();
        BranchRow {
            reference: RefName::new("refs/heads/main").unwrap(),
            name: name.to_owned(),
            local: local.map(branch),
            tip: ObjectId::parse(&"a".repeat(40)).unwrap(),
            committed: SystemTime::UNIX_EPOCH,
            upstream: upstream.map(|(name, exists)| Upstream {
                remote: RemoteName::origin(),
                branch: branch(name),
                exists,
                ahead: 0,
                behind: 0,
            }),
            is_current: false,
            elsewhere: None,
            has_stash: false,
        }
    }

    #[test]
    fn the_target_has_the_name_that_the_service_knows() {
        let name = |row: BranchRow| target(&row).unwrap().to_string();
        assert_eq!(name(row("main", Some("main"), Some(("main", true)))), "main");
        assert_eq!(name(row("trunk", Some("trunk"), Some(("main", true)))), "main", "it is called otherwise there");
        assert_eq!(name(row("main", Some("main"), Some(("gone", false)))), "main");
        assert_eq!(name(row("origin/release/2", None, None)), "release/2");
    }

    #[test]
    fn each_service_has_its_word() {
        assert_eq!(title(ServiceKind::GitLab, false), "Create merge request");
        assert_eq!(title(ServiceKind::Bitbucket, true), "Show pull request");
    }
}
