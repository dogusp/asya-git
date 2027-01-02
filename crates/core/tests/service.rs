//! A repository at its service: signing in, publishing, forking, pull requests, pictures. `mock` stands in for GitHub with answers as in
//! docs.github.com, and made-up values. Nothing goes to the network: what git itself would push is sent to a place where nobody listens.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    path::{Path, PathBuf},
    sync::{
        Arc,
        atomic::{AtomicBool, Ordering},
    },
    time::Duration,
};

use asya_for_git_core::{Action, Client, Command, Event, ForkedFrom, HistoryOf, Kept, Part, Publish, RemoteButton, Server, SigningIn};
use asya_for_git_model::{
    AccountId, CheckState, FailureKind, NewRepository, PullRequestState, RemoteAddress, RemoteName, ServiceKind, Visibility,
};
use common::{Yard, branch, done, yard_with};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{method, path, path_regex},
};

const LAMP: &str = "https://github.com/harbour/lamp.git";

/// Somebody is signed in there.
async fn stage() -> (MockServer, Yard, AccountId) {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    yard.configure("[url \"http://127.0.0.1:9/\"]\n\tpushInsteadOf = https://github.com/\n");
    let id = common::sign_in(&yard).await;
    (mock, yard, id)
}

/// A repository with this remote, which was never fetched.
fn with_remote(yard: &Yard, address: &str) -> PathBuf {
    let root = yard.boat("lamp", &[("a", "one\n")]);
    yard.git(&root, &["remote", "add", "origin", address]);
    root
}

fn node(name: &str, parent: Option<&str>) -> Value {
    json!({
        "nameWithOwner": name, "description": null, "visibility": "PUBLIC", "isArchived": false, "isEmpty": false,
        "viewerPermission": "WRITE", "url": format!("https://github.com/{name}"), "sshUrl": format!("git@github.com:{name}.git"),
        "defaultBranchRef": { "name": "main" }, "parent": parent.map(|parent| json!({ "nameWithOwner": parent }))
    })
}

fn made(name: &str) -> Value {
    json!({
        "id": 1, "name": "lamp", "full_name": name, "owner": { "login": "mara", "id": 7 }, "private": false, "visibility": "public",
        "html_url": format!("https://github.com/{name}"), "description": null, "fork": false,
        "clone_url": format!("https://github.com/{name}.git"), "ssh_url": format!("git@github.com:{name}.git"), "default_branch": "main",
        "archived": false, "permissions": { "admin": true, "push": true, "pull": true }
    })
}

/// Answers each question of GraphQL by what stands in it.
async fn graph(mock: &MockServer, answer: impl Fn(&str, &Value) -> Value + Send + Sync + 'static) {
    let respond = move |request: &Request| {
        let body: Value = request.body_json().unwrap();
        let repository = answer(body["query"].as_str().unwrap(), &body["variables"]);
        ResponseTemplate::new(200).set_body_json(json!({ "data": { "repository": repository } }))
    };
    Mock::given(method("POST")).and(path("/api-host/graphql")).respond_with(respond).mount(mock).await;
}

async fn asked(mock: &MockServer, what: &str) -> usize {
    let all = mock.received_requests().await.unwrap();
    all.iter().filter(|request| request.url.path().contains(what) || String::from_utf8_lossy(&request.body).contains(what)).count()
}

fn address_of(yard: &Yard, root: &Path, remote: &str) -> String {
    yard.git(root, &["config", "--get", &format!("remote.{remote}.url")])
}

#[tokio::test(flavor = "multi_thread")]
async fn a_repository_is_published_and_what_failed_can_be_done_later() {
    let (mock, yard, account) = stage().await;
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    assert_eq!(repo.forked_from(), ForkedFrom::NotKnown);
    assert_eq!(repo.possible().why_not(Action::ViewAtService), Some("This repository is at no service"));
    Mock::given(method("POST"))
        .and(path("/api-host/user/repos"))
        .respond_with(ResponseTemplate::new(201).set_body_json(made("mara/lamp")))
        .mount(&mock)
        .await;
    let publish = || Publish {
        account: account.clone(),
        new: NewRepository { owner: "mara".into(), name: "lamp".into(), description: String::new(), visibility: Visibility::Public },
        over_ssh: false,
    };
    // Nobody listens where git would send it.
    assert!(repo.publish(publish(), CancellationToken::new()).await.is_err());
    assert_eq!(address_of(&yard, &root, "origin"), "https://github.com/mara/lamp.git");
    assert_eq!(repo.remote_button(), Some(RemoteButton::PublishBranch(RemoteName::origin())));
    assert_eq!(repo.account(), Some(account.clone()));
    assert!(repo.possible().can(Action::Push) && repo.possible().can(Action::ViewAtService));
    // A second one would not be the same.
    let again = repo.publish(publish(), CancellationToken::new()).await;
    assert!(matches!(again.unwrap_err().kind, FailureKind::Exists(_)));
    assert_eq!(asked(&mock, "/user/repos").await, 1);
}

/// The list leads to the page of any of its repositories, by what was seen of it last.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_of_the_list_has_its_page() {
    let (mock, yard, account) = stage().await;
    graph(&mock, |_, _| node("harbour/lamp", None)).await;
    let id = yard.open(&with_remote(&yard, LAMP)).await.id();
    yard.until(|| yard.core.why_no_page(id).is_none()).await;
    assert_eq!(yard.core.page_of(id).await, Ok(Some("https://github.com/harbour/lamp".to_owned())));

    let alone = yard.open(&yard.boat("raft", &[("a", "one\n")])).await.id();
    assert_eq!(yard.core.why_no_page(alone), Some("This repository is at no service"));
    assert_eq!(yard.core.page_of(alone).await.unwrap_err().kind, FailureKind::NotFound);

    yard.core.sign_out(&account).await.unwrap();
    assert_eq!(yard.core.why_no_page(id), Some("Nobody is signed in at its service"));
}

/// The user has an `upstream` already, which leads somewhere else and stays as it is.
#[tokio::test(flavor = "multi_thread")]
async fn a_fork_leaves_the_users_remotes_alone() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    yard.git(&root, &["remote", "add", "upstream", "https://git.example/old/lamp.git"]);
    let repo = yard.open(&root).await;
    graph(
        &mock,
        |_, variables| {
            if variables["owner"] == "mara" { node("mara/lamp", Some("harbour/lamp")) } else { node("harbour/lamp", None) }
        },
    )
    .await;
    Mock::given(method("POST"))
        .and(path("/api-host/repos/harbour/lamp/forks"))
        .respond_with(ResponseTemplate::new(202).set_body_json(made("mara/lamp")))
        .mount(&mock)
        .await;
    assert_eq!(repo.at_service().await.unwrap().name, "lamp");
    assert_eq!(repo.forked_from(), ForkedFrom::Nothing);
    let fork = repo.fork(None, CancellationToken::new()).await.unwrap();
    assert_eq!(fork.key, "mara/lamp");
    assert_eq!(address_of(&yard, &root, "origin"), "https://github.com/mara/lamp.git");
    assert_eq!(address_of(&yard, &root, "upstream"), "https://git.example/old/lamp.git");
    assert_eq!(address_of(&yard, &root, "upstream-2"), LAMP);
    // Its default branch has a place to go to now.
    assert_eq!(repo.at_service().await.unwrap().parent.as_deref(), Some("harbour/lamp"));
    assert_eq!(repo.forked_from(), ForkedFrom::Repository("harbour/lamp".into()));
    assert!(repo.possible().can(Action::PullRequest));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_fork_that_was_not_made_changes_nothing() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    let repo = yard.open(&root).await;
    graph(&mock, |_, _| node("harbour/lamp", None)).await;
    Mock::given(method("POST"))
        .and(path("/api-host/repos/harbour/lamp/forks"))
        .respond_with(ResponseTemplate::new(403).set_body_json(json!({ "message": "Forking is disabled" })))
        .mount(&mock)
        .await;
    assert!(repo.fork(None, CancellationToken::new()).await.is_err());
    assert!(!matches!(repo.forked_from(), ForkedFrom::Repository(_)));
    assert_eq!(yard.git(&root, &["remote"]), "origin");
    assert_eq!(address_of(&yard, &root, "origin"), LAMP);
}

/// One of a stranger's fork can have the same branch name.
#[tokio::test(flavor = "multi_thread")]
async fn the_pull_request_of_this_branch_is_not_that_of_a_fork() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    let repo = yard.open(&root).await;
    let pull = |number: u64, is_fork: bool| {
        json!({
            "number": number, "title": "Turn the lamp", "body": "", "author": { "login": "sam" }, "createdAt": "2026-01-02T03:04:05Z",
            "updatedAt": "2026-01-03T03:04:05Z", "state": "OPEN", "isDraft": false, "baseRefName": "main", "headRefName": "main",
            "headRefOid": "6dcb09b5b57875f334f61aebed695e2e4193db5e", "isCrossRepository": is_fork,
            "url": format!("https://github.com/harbour/lamp/pull/{number}"),
            "headRepository": { "url": format!("https://github.com/{}/lamp", if is_fork { "sam" } else { "harbour" }) },
            "statusCheckRollup": { "state": "SUCCESS" }
        })
    };
    let pulls =
        json!({ "pullRequests": { "nodes": [pull(1, true), pull(2, false)], "pageInfo": { "hasNextPage": false, "endCursor": null } } });
    graph(&mock, move |query, _| if query.contains("pullRequests") { pulls.clone() } else { node("harbour/lamp", None) }).await;
    let found = repo.pull_request_here().await.unwrap().unwrap();
    assert_eq!((found.number, found.state, found.checks), (2, PullRequestState::Open, Some(CheckState::Passed)));
    let all = repo.pull_requests(None).await.unwrap();
    assert_eq!((all.items.len(), all.left_out), (2, 0));
    let stranger = repo.branch_of(&all.items[0]).await.unwrap();
    assert_eq!((stranger.name, stranger.source.to_string().as_str()), (branch("pr/1"), "refs/pull/1/head"));
}

/// One of the checks failed and is run again; what the branch asks for comes from both kinds of rules.
#[tokio::test(flavor = "multi_thread")]
async fn checks_are_told_and_run_again_and_the_rules_of_the_branch_are_known() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    let repo = yard.open(&root).await;
    let run = json!({
        "__typename": "CheckRun", "databaseId": 399, "name": "build", "status": "COMPLETED", "conclusion": "FAILURE", "title": "1 error",
        "startedAt": "2026-01-20T17:42:40Z", "completedAt": "2026-01-20T17:44:39Z", "detailsUrl": "https://github.com/harbour/lamp/x",
        "url": "https://github.com/x", "steps": { "nodes": [] },
        "checkSuite": { "app": { "slug": "github-actions", "name": "GitHub Actions" }, "workflowRun": { "workflow": { "name": "CI" } } }
    });
    let checks = json!({ "object": { "statusCheckRollup": { "contexts": {
        "nodes": [run], "pageInfo": { "hasNextPage": false, "endCursor": null } } } } });
    let protection = json!({ "ref": { "refUpdateRule": { "requiredApprovingReviewCount": null, "requiresSignatures": true,
        "allowsForcePushes": false, "requiresLinearHistory": false, "viewerCanPush": true } } });
    graph(&mock, move |query, _| match query {
        query if query.contains("contexts") => checks.clone(),
        query if query.contains("refUpdateRule") => protection.clone(),
        _ => node("harbour/lamp", None),
    })
    .await;
    Mock::given(method("GET"))
        .and(path("/api-host/repos/harbour/lamp/rules/branches/main"))
        .respond_with(
            ResponseTemplate::new(200)
                .set_body_json(json!([{ "type": "pull_request", "parameters": { "required_approving_review_count": 1 } }])),
        )
        .mount(&mock)
        .await;
    Mock::given(method("POST"))
        .and(path("/api-host/repos/harbour/lamp/actions/jobs/399/rerun"))
        .respond_with(ResponseTemplate::new(201).set_body_json(json!({})))
        .mount(&mock)
        .await;

    let head = repo.status().unwrap().head.commit().cloned().unwrap();
    let told = repo.checks(&head).await.unwrap();
    assert_eq!((told.all.len(), told.all[0].state, told.is_partial), (1, CheckState::Failed, false));
    // Whoever asks the service for the first time tells it too; this is about the new run.
    yard.events.lock().unwrap().clear();
    repo.run_again(&told.all[0]).await.unwrap();
    assert_eq!(asked(&mock, "/jobs/399/rerun").await, 1);
    let changed = |event: &Event| matches!(event, Event::Changed(_, Part::Service));
    assert!(yard.events.lock().unwrap().iter().any(changed));
    // The service still tells of the old run.
    assert_eq!(repo.checks(&head).await.unwrap().all[0].state, CheckState::Running);

    let rules = repo.rules().await.unwrap();
    assert!(rules.needs_pull_request && rules.needs_signature && rules.no_force_push && !rules.is_partial);
}

/// A history has many commits of few people.
#[tokio::test(flavor = "multi_thread")]
async fn a_picture_is_asked_for_once() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    yard.git(&root, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let repo = yard.open(&root).await;
    graph(&mock, |query, _| {
        if query.contains("avatarUrl") {
            json!({ "object": { "author": { "avatarUrl": "https://avatars.githubusercontent.com/u/7?v=4" } } })
        } else {
            node("harbour/lamp", None)
        }
    })
    .await;
    Mock::given(method("GET"))
        .and(path("/picture-host/avatars.githubusercontent.com/u/7"))
        .respond_with(ResponseTemplate::new(200).set_body_raw(b"made up".to_vec(), "image/png"))
        .mount(&mock)
        .await;
    let history = repo.history(&HistoryOf::Here).await.unwrap();
    let rows = repo.commits(&history, 0, 10).await.unwrap();
    let (one, two) = tokio::join!(repo.author_picture(&rows[0].commit), repo.author_picture(&rows[1].commit));
    assert_eq!(one.unwrap().unwrap().bytes, b"made up");
    assert_eq!(two.unwrap().unwrap().kind, "image/png");
    assert_eq!((asked(&mock, "avatarUrl").await, asked(&mock, "/picture-host/").await), (1, 1));
    let mut nobody = rows[0].commit.clone();
    nobody.author.person.email.clear();
    assert_eq!(repo.author_picture(&nobody).await, Ok(None));
}

/// Begins a sign-in at the stand-in, where asking for the token gives `answer`.
async fn signing_in(mock: &MockServer, yard: &Yard, answer: Value) -> SigningIn {
    let code = json!({
        "device_code": "made-up-device-code", "user_code": "WDJB-MJHT", "verification_uri": format!("{}/login/device", mock.uri()),
        "expires_in": 900, "interval": 1
    });
    for (at, answer) in [("/login/device/code", code), ("/login/oauth/access_token", answer)] {
        Mock::given(method("POST")).and(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(answer)).mount(mock).await;
    }
    let client = Client::new("made-up-client-id").unwrap();
    yard.core.sign_in(Server::public(ServiceKind::GitHub).unwrap(), Some(client)).await.unwrap()
}

/// From the button to the account in the list. The token is in the credential store and nowhere else.
#[tokio::test(flavor = "multi_thread")]
async fn who_signed_in_is_in_the_list_and_their_token_is_not() {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    let user =
        json!({ "login": "mara", "id": 7, "avatar_url": "https://avatars.githubusercontent.com/u/7?v=4", "type": "User", "name": "Mara" });
    let emails = json!([{ "email": "mara@boats.example", "verified": true, "primary": true, "visibility": "private" }]);
    for (at, answer) in [("/api-host/user", user), ("/api-host/user/emails", emails)] {
        Mock::given(method("GET")).and(path(at)).respond_with(ResponseTemplate::new(200).set_body_json(answer)).mount(&mock).await;
    }
    let signing = signing_in(&mock, &yard, json!({ "access_token": "made-up-access", "token_type": "bearer" })).await;
    assert_eq!(signing.code().unwrap().0, "WDJB-MJHT");
    assert_eq!(signing.address(), format!("{}/login/device", mock.uri()));
    let (account, kept) = signing.finish().await.unwrap();
    assert_eq!((account.login.as_str(), kept), ("mara", Kept::InStore));
    assert_eq!(yard.core.accounts(), [account]);
    assert!(yard.heard(&Event::Accounts) && !format!("{:?}", yard.events.lock().unwrap()).contains("made-up-access"));
    assert_eq!(yard.secrets.keys(), ["github:github.com:7"]);
    yard.store.settle().await.unwrap();
    for file in std::fs::read_dir(yard.path("state")).unwrap().chain(std::fs::read_dir(yard.path("settings")).unwrap()) {
        let file = file.unwrap().path();
        let content = match std::fs::read(&file) {
            Ok(content) => content,
            // The lock of the store that is open: nobody else reads that on Windows.
            Err(error) if cfg!(windows) && error.raw_os_error() == Some(33) => continue,
            Err(_) if file.is_dir() => continue,
            Err(error) => panic!("{}: {error}", file.display()),
        };
        assert!(!String::from_utf8_lossy(&content).contains("made-up-access"), "{}", file.display());
    }
}

/// The browser said yes and a token came, but the service does not say whose it is. Then nobody is signed in, and the token is nowhere.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_is_refused_at_the_very_end_leaves_nobody() {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    Mock::given(method("GET"))
        .and(path("/api-host/user"))
        .respond_with(ResponseTemplate::new(401).set_body_json(json!({ "message": "Bad credentials" })))
        .mount(&mock)
        .await;
    let signing = signing_in(&mock, &yard, json!({ "access_token": "made-up-access", "token_type": "bearer" })).await;
    let failure = signing.finish().await.unwrap_err();
    assert!(!format!("{failure:?}").contains("made-up-access"));
    assert_eq!(asked(&mock, "/api-host/user").await, 1, "it did get that far");
    assert!(yard.core.accounts().is_empty() && yard.secrets.keys().is_empty() && !yard.heard(&Event::Accounts));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_is_stopped_leaves_nobody() {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    let signing = signing_in(&mock, &yard, json!({ "error": "authorization_pending" })).await;
    let stop = signing.stopper();
    let waiting = tokio::spawn(signing.finish());
    stop.stop();
    assert_eq!(waiting.await.unwrap().unwrap_err().kind, FailureKind::Cancelled);
    assert!(yard.core.accounts().is_empty() && yard.secrets.keys().is_empty() && !yard.heard(&Event::Accounts));
}

/// Without a sign-in nothing of the service is offered, and git goes on with the user's own setup.
#[tokio::test(flavor = "multi_thread")]
async fn without_a_sign_in_the_service_is_not_asked() {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    let repo = yard.open(&with_remote(&yard, LAMP)).await;
    assert_eq!(repo.possible().why_not(Action::ViewAtService), Some("Nobody is signed in at its service"));
    assert!(matches!(repo.at_service().await.unwrap_err().kind, FailureKind::SignIn(_)));
    let other = RemoteAddress::parse("https://git.example/harbour/lamp.git").unwrap();
    done(&repo, Command::ChangeRemote(RemoteName::origin(), other)).await;
    assert!(mock.received_requests().await.unwrap().is_empty());
}

/// The end of a day: a branch with a commit is sent, and the page opens where its pull request is finished. The remote is read at the service and written to in a
/// folder, which the user named here as a remote of its own.
#[tokio::test(flavor = "multi_thread")]
async fn a_branch_is_sent_and_its_pull_request_begun() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    let hub = yard.path("hub");
    yard.git(&root, &["clone", "-q", "--bare", ".", hub.to_str().unwrap()]);
    yard.git(&root, &["config", "remote.origin.pushurl", hub.to_str().unwrap()]);
    let repo = yard.open(&root).await;
    graph(&mock, |_, _| node("harbour/lamp", None)).await;
    let folder = RemoteAddress::parse(hub.to_str().unwrap()).unwrap();
    done(&repo, Command::AddRemote(RemoteName::new("hub").unwrap(), folder)).await;
    let switch = Some(asya_for_git_core::Carry::Bring);
    done(&repo, Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch }).await;
    std::fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, common::commit("Longer bow")).await;
    done(&repo, Command::Publish(RemoteName::origin(), branch("bow"))).await;
    assert_eq!(yard.git(&hub, &["log", "--format=%s", "bow"]), "Longer bow\nfirst");
    let page = repo.new_pull_request_page(&branch("main")).await.unwrap();
    assert_eq!(page, "https://github.com/harbour/lamp/compare/main...bow?quick_pull=1");
}

/// Lets the time go by at once, for whatever waits.
async fn later(time: Duration) {
    // What was just answered has to begin its wait first.
    tokio::time::sleep(Duration::from_millis(200)).await;
    tokio::time::pause();
    tokio::time::advance(time + Duration::from_millis(1)).await;
    tokio::time::resume();
}

/// The service has one pull request, of the user's own, whose last checks ended so, and `sam` approved it once `is_reviewed` says so.
async fn one_pull_request(mock: &MockServer, checks: &str, is_reviewed: &Arc<AtomicBool>) {
    let pull = json!({
        "number": 5, "title": "Turn the lamp", "body": "", "author": { "login": "mara" }, "createdAt": "2026-01-02T03:04:05Z",
        "updatedAt": "2026-01-03T03:04:05Z", "state": "OPEN", "isDraft": false, "baseRefName": "main", "headRefName": "bow",
        "headRefOid": "6dcb09b5b57875f334f61aebed695e2e4193db5e", "isCrossRepository": false,
        "url": "https://github.com/harbour/lamp/pull/5", "headRepository": { "url": "https://github.com/harbour/lamp" },
        "statusCheckRollup": { "state": checks }
    });
    let pulls = json!({ "pullRequests": { "nodes": [pull], "pageInfo": { "hasNextPage": false, "endCursor": null } } });
    let told = Arc::clone(is_reviewed);
    graph(mock, move |query, _| {
        let none = json!({ "nodes": [], "pageInfo": { "hasPreviousPage": false, "startCursor": null } });
        // No time is told, so it comes with every answer.
        let review = json!({
            "id": "review-1", "author": { "login": "sam" }, "state": "APPROVED", "body": "Good.", "submittedAt": null,
            "url": "https://github.com/harbour/lamp/pull/5", "comments": { "nodes": [] }
        });
        match query {
            query if query.contains("pullRequests") => pulls.clone(),
            query if query.contains("pullRequest(number") => {
                let mut reviews = none.clone();
                if told.load(Ordering::Relaxed) {
                    reviews["nodes"] = json!([review]);
                }
                json!({ "pullRequest": { "comments": none, "reviews": reviews } })
            }
            _ => node("harbour/lamp", None),
        }
    })
    .await;
}

/// With notifications switched off as a whole the lists are still kept fresh, and nothing else is asked or told.
#[tokio::test]
async fn without_notifications_nobody_asks_what_others_said() {
    let (mock, yard, _) = stage().await;
    yard.store.change_settings(|settings| {
        settings.advanced.background_fetch = false;
        settings.notifications.enabled = false;
    });
    one_pull_request(&mock, "FAILURE", &Arc::new(AtomicBool::new(true))).await;
    let _repo = yard.open(&with_remote(&yard, LAMP)).await;
    let count = |wanted: fn(&Event) -> bool| yard.events.lock().unwrap().iter().filter(|event| wanted(event)).count();
    let is_news = |event: &Event| matches!(event, Event::News(_));
    let is_told = |event: &Event| matches!(event, Event::Changed(_, Part::Service));
    // Once for what the repository is there, and once for its list.
    yard.until(|| count(is_told) == 2).await;
    later(Duration::from_mins(5)).await;
    yard.until(|| count(is_told) == 3).await;
    assert_eq!((count(is_news), asked(&mock, "pullRequest(number").await), (0, 0));

    // Both were there all the time.
    yard.store.change_settings(|settings| settings.notifications.enabled = true);
    later(Duration::from_mins(5)).await;
    yard.until(|| count(is_news) == 2).await;
    assert_eq!(asked(&mock, "pullRequest(number").await, 1);
}

/// The branch is called otherwise at the remote, and the network is not there at first. What was told counts for a while when it goes again, and not for ever.
#[tokio::test]
async fn the_rules_of_the_branch_at_the_remote_are_asked_for_again_and_kept_for_a_while() {
    let (mock, yard, id) = stage().await;
    // Time goes by for everything here, and nobody is to fetch from the real address.
    yard.store.change_settings(|settings| settings.advanced.background_fetch = false);
    let root = with_remote(&yard, LAMP);
    yard.git(&root, &["update-ref", "refs/remotes/origin/sam/lamp", "HEAD"]);
    yard.git(&root, &["config", "branch.main.remote", "origin"]);
    yard.git(&root, &["config", "branch.main.merge", "refs/heads/sam/lamp"]);
    yard.git(&root, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let is_up = Arc::new(AtomicBool::new(false));
    graph(&mock, |query, _| {
        if query.contains("refUpdateRule") {
            json!({ "ref": null })
        } else if query.contains("pullRequests") {
            json!({ "pullRequests": { "nodes": [], "pageInfo": { "hasNextPage": false, "endCursor": null } } })
        } else {
            node("harbour/lamp", None)
        }
    })
    .await;
    let answers = Arc::clone(&is_up);
    Mock::given(method("GET"))
        .and(path_regex("^/api-host/repos/harbour/lamp/rules/branches/"))
        .respond_with(move |_: &Request| {
            if answers.load(Ordering::Relaxed) {
                ResponseTemplate::new(200).set_body_json(json!([{ "type": "non_fast_forward" }]))
            } else {
                ResponseTemplate::new(500)
            }
        })
        .mount(&mock)
        .await;
    let repo = yard.open(&root).await;
    let times = async || asked(&mock, "/rules/branches/").await;
    // What the repository asks by itself when it is opened tells the same: once for what it is at its service, and once for its list. It has to be over, so that
    // what is told later comes from the rules.
    let told = || yard.events.lock().unwrap().iter().filter(|event| matches!(event, Event::Changed(_, Part::Service))).count();
    yard.until(|| told() == 2).await;
    assert_eq!(repo.branch_at_remote(), Some(branch("sam/lamp")));
    assert!(repo.rules().await.is_err());
    assert_eq!((repo.known_rules(), repo.possible().doubt(Action::ForcePush)), (None, None));

    // The next one who asks hears it, and everybody who shows it is told.
    is_up.store(true, Ordering::Relaxed);
    assert_eq!(told(), 2, "what failed is told to whoever asked");
    let rules = repo.rules().await.unwrap();
    assert!(rules.no_force_push && told() == 3);
    assert_eq!((repo.rules().await, told()), (Ok(rules.clone()), 3), "nothing new");
    assert_eq!((asked(&mock, "refs/heads/sam/lamp").await, asked(&mock, "refs/heads/main").await), (1, 0));
    assert_eq!(repo.possible().doubt(Action::ForcePush), Some("This branch takes no forced push at its service"));
    let before = times().await;
    let replaced = repo.force_push().await.unwrap();
    assert_eq!((replaced.branch, replaced.there, replaced.rules), (branch("main"), branch("sam/lamp"), Some(rules.clone())));
    assert_eq!(times().await, before, "it was told just now");

    // Nobody is signed in any more, and then somebody is again.
    let account = yard.core.accounts().remove(0);
    yard.store.change_state(|state| state.remove_account(&id));
    assert!(matches!(repo.rules().await.unwrap_err().kind, FailureKind::SignIn(_)));
    assert_eq!(repo.known_rules(), None);
    yard.store.change_state(|state| state.put_account(account));
    assert_eq!(repo.rules().await, Ok(rules.clone()));

    is_up.store(false, Ordering::Relaxed);
    later(Duration::from_mins(5)).await;
    assert!(repo.rules().await.is_err());
    assert!(times().await > before, "it was asked again");
    assert_eq!(repo.known_rules(), Some(rules.clone()), "it is still the best that is known");
    assert_eq!(repo.force_push().await.unwrap().rules, Some(rules));
    later(Duration::from_hours(1)).await;
    assert_eq!(repo.known_rules(), None);
}

/// Two people share the computer, or one has two accounts. What one of them may do says nothing about the other.
#[tokio::test(flavor = "multi_thread")]
async fn the_rules_of_one_account_are_not_shown_to_another() {
    let (mock, yard, mara) = stage().await;
    yard.store.change_settings(|settings| settings.advanced.background_fetch = false);
    let sam = common::sign_in_as(&yard, "8", "sam", "second-access").await;
    graph(&mock, |query, _| if query.contains("refUpdateRule") { json!({ "ref": null }) } else { node("harbour/lamp", None) }).await;
    Mock::given(method("GET"))
        .and(path("/api-host/repos/harbour/lamp/rules/branches/main"))
        .respond_with(|request: &Request| {
            let is_mara = request.headers.get("authorization").is_some_and(|value| value.to_str().unwrap().ends_with("first-access"));
            let rules = if is_mara { json!([{ "type": "non_fast_forward" }]) } else { json!([]) };
            ResponseTemplate::new(200).set_body_json(rules)
        })
        .mount(&mock)
        .await;
    let repo = yard.open(&with_remote(&yard, LAMP)).await;
    repo.use_account(Some(mara.clone()));
    assert!(repo.rules().await.unwrap().no_force_push);
    assert!(repo.possible().doubt(Action::ForcePush).is_some());

    repo.use_account(Some(sam));
    assert_eq!((repo.known_rules(), repo.possible().doubt(Action::ForcePush)), (None, None));
    assert!(!repo.rules().await.unwrap().no_force_push);

    repo.use_account(Some(mara));
    assert_eq!(repo.known_rules(), None, "those are the other one's");
    assert!(repo.rules().await.unwrap().no_force_push);
    assert_eq!(asked(&mock, "/rules/branches/").await, 3);
}

/// The service has a rule that it did not tell.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_push_that_is_refused_by_a_rule_has_the_rules_asked_for_again() {
    let (mock, yard, _) = stage().await;
    let root = with_remote(&yard, LAMP);
    let hub = yard.path("hub");
    yard.git(&root, &["clone", "-q", "--bare", ".", hub.to_str().unwrap()]);
    yard.git(&root, &["config", "remote.origin.pushurl", hub.to_str().unwrap()]);
    yard.git(&root, &["update-ref", "refs/remotes/origin/main", "HEAD"]);
    yard.git(&root, &["config", "branch.main.remote", "origin"]);
    yard.git(&root, &["config", "branch.main.merge", "refs/heads/main"]);
    yard.git(&root, &["commit", "-q", "--allow-empty", "-m", "second"]);
    let hook = hub.join("hooks/pre-receive");
    std::fs::create_dir_all(hub.join("hooks")).unwrap();
    std::fs::write(&hook, "#!/bin/sh\necho 'error: GH006: Protected branch update failed for refs/heads/main.' >&2\nexit 1\n").unwrap();
    common::can_run(&hook);
    graph(&mock, |query, _| if query.contains("refUpdateRule") { json!({ "ref": null }) } else { node("harbour/lamp", None) }).await;
    Mock::given(method("GET"))
        .and(path("/api-host/repos/harbour/lamp/rules/branches/main"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&mock)
        .await;
    let repo = yard.open(&root).await;
    let folder = RemoteAddress::parse(hub.to_str().unwrap()).unwrap();
    done(&repo, Command::AddRemote(RemoteName::new("hub").unwrap(), folder)).await;
    repo.rules().await.unwrap();
    repo.rules().await.unwrap();
    assert_eq!(asked(&mock, "/rules/branches/").await, 1);
    let refused = common::run(&repo, Command::Push { branch: branch("main"), without_hooks: false }).await;
    let kind = refused.unwrap_err().kind;
    assert!(matches!(kind, FailureKind::RefusedByRule(_)), "{kind:?}");
    repo.rules().await.unwrap();
    assert_eq!(asked(&mock, "/rules/branches/").await, 2);
}

/// While the window is seen, the service is asked every five minutes, otherwise every fifteen. A review that comes meanwhile is told once.
#[tokio::test]
async fn news_come_over_time_and_each_of_them_once() {
    let (mock, yard, _) = stage().await;
    // Time goes by for everything here, and nobody is to fetch from the real address.
    yard.store.change_settings(|settings| settings.advanced.background_fetch = false);
    let is_reviewed = Arc::new(AtomicBool::new(false));
    one_pull_request(&mock, "SUCCESS", &is_reviewed).await;
    let repo = yard.open(&with_remote(&yard, LAMP)).await;
    let times = async |wanted: usize| {
        let so = async {
            // The talk is asked for after the list, so the round is over with it.
            while asked(&mock, "pullRequest(number").await < wanted {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
        };
        tokio::time::timeout(Duration::from_secs(20), so).await.unwrap();
    };
    let news = || yard.events.lock().unwrap().iter().filter(|event| matches!(event, Event::News(_))).count();
    let minutes = |count: u64| Duration::from_secs(count * 60);

    times(1).await;
    assert_eq!(news(), 0);

    // The user comes back to the window, twice: what is shown is asked for again, once, and not what others said.
    let told = || yard.events.lock().unwrap().iter().filter(|event| matches!(event, Event::Changed(_, Part::Service))).count();
    let before = told();
    repo.ask_service_soon();
    repo.ask_service_soon();
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(told(), before, "not at once: it was asked just now");
    later(Duration::from_secs(10)).await;
    yard.until(|| told() == before + 1).await;
    later(Duration::from_secs(20)).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!((told(), asked(&mock, "pullRequest(number").await), (before + 1, 1));

    is_reviewed.store(true, Ordering::Relaxed);
    later(minutes(5)).await;
    yard.until(|| news() == 1).await;
    let title =
        yard.events.lock().unwrap().iter().find_map(|event| if let Event::News(news) = event { Some(news.title.clone()) } else { None });
    assert_eq!(title.as_deref(), Some("sam approved"));

    // The same answer again is no news. From here on nobody looks at the window.
    repo.set_seen(false);
    later(minutes(5)).await;
    times(3).await;
    later(minutes(5)).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(asked(&mock, "pullRequest(number").await, 3, "five minutes are too early now");
    later(minutes(10)).await;
    times(4).await;
    tokio::time::sleep(Duration::from_millis(200)).await;
    assert_eq!(news(), 1);
}
