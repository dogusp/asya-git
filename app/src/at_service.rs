//! The pages of the open repository at its service, and the pull request of the branch that is checked out (docs/DESIGN.md §3, §4). Each opens in the
//! user's browser.

use std::{
    future::Future,
    sync::{Mutex, PoisonError},
};

use asya_for_git_core::{Action, BranchRow, Place, RemoteButton, Repo};
use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, PullRequest, RepositoryId, ServiceKind};

use crate::{
    commands::{CommandId, Handler, Table},
    desk, doing, notices, open, shown, syncing,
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

/// What the command is called: with a pull request it shows that one, otherwise it says what it sends first, and GitLab has its own word.
pub(crate) const fn title(service: ServiceKind, is_there: bool, first: Option<&RemoteButton>) -> &'static str {
    let is_gitlab = matches!(service, ServiceKind::GitLab);
    match (is_gitlab, is_there, first) {
        (true, true, _) => "Show merge request",
        (false, true, _) => "Show pull request",
        (true, false, Some(RemoteButton::PublishBranch(_))) => "Publish and create merge request",
        (false, false, Some(RemoteButton::PublishBranch(_))) => "Publish and create pull request",
        (true, false, Some(RemoteButton::Push { .. })) => "Push and create merge request",
        (false, false, Some(RemoteButton::Push { .. })) => "Push and create pull request",
        (true, false, _) => "Create merge request",
        (false, false, _) => "Create pull request",
    }
}

/// "#12 Longer bow".
pub(crate) fn named(service: ServiceKind, request: &PullRequest) -> String {
    format!("{}{} {}", service.words().number, request.number, shown::line(&request.title))
}

/// The branch everything goes into, as the service calls it.
pub(crate) fn into(repo: &Repo) -> Option<BranchName> {
    target(&repo.known_branches()?.matching("").default?)
}

pub(crate) fn target(default: &BranchRow) -> Option<BranchName> {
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
    open_found(async move { address(&repo, wanted).await });
}

/// The page of a branch, by the name it has there.
pub(crate) fn show_branch(repo: Repo, branch: BranchName) {
    open_found(async move { repo.page(Place::Branch(&branch)).await });
}

/// The page of a repository of the list, which need not be open.
pub(crate) fn show_repository(id: RepositoryId) {
    let Some(core) = open::core() else { return };
    open_found(async move { core.page_of(id).await });
}

/// Opens the page that the service names.
fn open_found(page: impl Future<Output = Result<Option<String>, Failure>> + Send + 'static) {
    notices::action_begins();
    desk::spawn(async move {
        match page.await {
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

fn pull_request() {
    if let Some(repo) = open::repo() {
        show_or_begin(repo, None);
    }
}

/// Shows the pull request of the branch, or begins one at the service, into `base` or else the default branch. What the remote does not have yet is sent first: without it the page would be
/// about another state, or about no branch at all.
pub(crate) fn show_or_begin(repo: Repo, base: Option<BranchName>) {
    let Some(branch) = repo.branch() else { return };
    notices::action_begins();
    desk::spawn(async move {
        match repo.pull_request_here().await {
            Ok(Some(request)) => open_page(&request.page, None).await,
            Ok(None) => begin(repo, branch, base),
            Err(failure) => notices::failed(NOT_OPENED, &failure, &[]),
        }
    });
}

/// What the button that begins a pull request does first, for its words: "Push and create". None if the remote has all of it.
pub(crate) const fn sends_first(button: Option<&RemoteButton>) -> Option<&'static str> {
    match button {
        Some(RemoteButton::PublishBranch(_)) => Some("Publish"),
        Some(RemoteButton::Push { .. }) => Some("Push"),
        _ => None,
    }
}

/// Asking and sending take their time, and the user can go to another branch meanwhile: what was asked for is not about that one.
fn is_still_on(repo: &Repo, branch: &BranchName) -> bool {
    let is_there = repo.branch().as_ref() == Some(branch);
    if !is_there {
        notices::trouble(NOT_OPENED, &format!("It was asked for {branch}, and another branch is checked out now."));
    }
    is_there
}

fn begin(repo: Repo, branch: BranchName, base: Option<BranchName>) {
    if !is_still_on(&repo, &branch) {
        return;
    }
    let waits = sends_first(repo.remote_button().as_ref()).is_some();
    match syncing::push(&repo).filter(|_| waits) {
        Some(command) => {
            let after = repo.clone();
            doing::run_then(repo, command, move |is_done| {
                if is_done {
                    desk::spawn(open_new(after, branch, base));
                }
            });
        }
        None => {
            desk::spawn(open_new(repo, branch, base));
        }
    }
}

async fn open_new(repo: Repo, branch: BranchName, base: Option<BranchName>) {
    if !is_still_on(&repo, &branch) {
        return;
    }
    let Some(into) = base.or_else(|| into(&repo)) else {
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
    fn what_the_remote_lacks_is_sent_before_the_page_opens() {
        let remote = RemoteName::origin;
        assert_eq!(sends_first(Some(&RemoteButton::PublishBranch(remote()))), Some("Publish"));
        assert_eq!(sends_first(Some(&RemoteButton::Push { remote: remote(), ahead: 1 })), Some("Push"));
        // There is nothing to send, or sending would fail or replace what is there, which only the user decides.
        let others = [
            RemoteButton::Fetch(remote()),
            RemoteButton::Pull { remote: remote(), ahead: 1, behind: 1 },
            RemoteButton::ForcePush { remote: remote(), ahead: 1, behind: 1 },
            RemoteButton::PublishRepository,
        ];
        assert!(others.iter().all(|button| sends_first(Some(button)).is_none()) && sends_first(None).is_none());
    }

    #[test]
    fn each_service_has_its_word() {
        assert_eq!(title(ServiceKind::GitLab, false, None), "Create merge request");
        assert_eq!(title(ServiceKind::Bitbucket, true, None), "Show pull request");
    }

    #[test]
    fn the_command_says_what_it_sends_first() {
        let push = RemoteButton::Push { remote: RemoteName::origin(), ahead: 1 };
        let publish = RemoteButton::PublishBranch(RemoteName::origin());
        assert_eq!(title(ServiceKind::GitHub, false, Some(&push)), "Push and create pull request");
        assert_eq!(title(ServiceKind::GitLab, false, Some(&publish)), "Publish and create merge request");
        assert_eq!(title(ServiceKind::GitHub, true, Some(&push)), "Show pull request", "nothing is sent for one that is there");
        for button in [push, publish] {
            // Its words and what is done go together.
            let first = sends_first(Some(&button)).unwrap();
            assert!(title(ServiceKind::GitHub, false, Some(&button)).starts_with(first));
        }
    }
}
