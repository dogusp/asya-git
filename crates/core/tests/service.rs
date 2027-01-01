//! A repository at its service: signing in, publishing, forking, pull requests, pictures. `mock` stands in for GitHub with answers as in
//! docs.github.com, and made-up values. Nothing goes to the network: what git itself would push is sent to a place where nobody listens.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::path::{Path, PathBuf};

use asya_for_git_core::{Action, Client, Command, Event, ForkedFrom, HistoryOf, Kept, Part, Publish, RemoteButton, Server, SigningIn};
use asya_for_git_model::{
    Account, AccountId, CheckState, FailureKind, Host, NewRepository, PullRequestState, RemoteAddress, RemoteName, ServiceKind, Visibility,
};
use asya_for_git_system::secrets::SecretStore as _;
use common::{Yard, branch, done, yard_with};
use serde_json::{Value, json};
use tokio_util::sync::CancellationToken;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{method, path},
};

const LAMP: &str = "https://github.com/harbour/lamp.git";

/// Somebody is signed in there.
async fn stage() -> (MockServer, Yard, AccountId) {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    yard.configure("[url \"http://127.0.0.1:9/\"]\n\tpushInsteadOf = https://github.com/\n");
    let id = AccountId { service: ServiceKind::GitHub, host: Host::parse("github.com").unwrap(), user: "7".into() };
    let secret = json!({
        "version": 1, "login": "mara", "access": "first-access", "refresh": null, "ends": null, "life": null,
        "client": "made-up-client-id", "client_secret": null, "redirect": null
    });
    yard.secrets.write("github:github.com:7", "a test", &secret.to_string().into()).await.unwrap();
    let account = Account { id: id.clone(), login: "mara".into(), name: "Mara".into(), emails: Vec::new(), avatar: None };
    yard.store.change_state(|state| state.put_account(account));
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
        let content = if file.is_file() { std::fs::read(&file).unwrap() } else { Vec::new() };
        assert!(!String::from_utf8_lossy(&content).contains("made-up-access"), "{}", file.display());
    }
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
