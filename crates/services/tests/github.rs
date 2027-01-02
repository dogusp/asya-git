//! GitHub. The samples are from docs.github.com/en/rest and docs.github.com/en/graphql (2026-12-31), with made-up values; see `common`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use asya_for_git_auth::Server;
use asya_for_git_model::{
    Capability, CheckState, FailureKind, ForkName, Host, NewPullRequest, NewRepository, Owner, OwnerKind, PullRequestState, ReviewVerdict,
    Rules, ServiceKind, Visibility,
};
use asya_for_git_services::{Checks, Place, Source};
use common::{SHA, Stage, address, all_repositories, at, branch, check, commit, has, ok, repository, status};
use serde_json::{Value, json};
use wiremock::ResponseTemplate;

async fn stage() -> Stage {
    Stage::of(ServiceKind::GitHub).await
}

fn repo(name: &str) -> Value {
    json!({
        "id": 1_296_269, "name": name, "full_name": format!("harbour-team/{name}"), "owner": { "login": "harbour-team", "id": 1 },
        "private": true, "visibility": "private", "html_url": format!("https://github.com/harbour-team/{name}"),
        "description": "The lamp and its keeper", "fork": false, "clone_url": format!("https://github.com/harbour-team/{name}.git"),
        "ssh_url": format!("git@github.com:harbour-team/{name}.git"), "default_branch": "main", "archived": false,
        "permissions": { "admin": false, "push": true, "pull": true }
    })
}

fn node() -> Value {
    json!({
        "nameWithOwner": "harbour-team/lighthouse", "description": null, "visibility": "PUBLIC", "isArchived": true, "isEmpty": false,
        "viewerPermission": "WRITE", "url": "https://github.com/harbour-team/lighthouse",
        "sshUrl": "git@github.com:harbour-team/lighthouse.git", "defaultBranchRef": { "name": "main" },
        "parent": { "nameWithOwner": "somebody/lighthouse" }
    })
}

fn pull(number: u64) -> Value {
    json!({
        "number": number, "title": "Turn the lamp faster", "body": "It *was* slow.", "author": { "login": "samrivera" },
        "createdAt": "2026-01-02T03:04:05Z", "updatedAt": "2026-01-03T03:04:05Z", "state": "OPEN", "isDraft": false,
        "baseRefName": "main", "headRefName": "faster", "headRefOid": SHA, "isCrossRepository": false,
        "url": format!("https://github.com/harbour-team/lighthouse/pull/{number}"),
        "headRepository": { "url": "https://github.com/harbour-team/lighthouse" }, "statusCheckRollup": { "state": "FAILURE" }
    })
}

fn within(repository: &Value) -> ResponseTemplate {
    ok(&json!({ "data": { "repository": repository } }))
}

#[tokio::test]
async fn repositories_come_page_by_page() {
    let stage = stage().await;
    let next = format!("<{}/api-host/user/repos?page=2>; rel=\"next\"", stage.mock.uri());
    let mut strange = repo("strange");
    strange["visibility"] = json!("something-new");
    strange["permissions"] = Value::Null;
    strange["clone_url"] = json!("https://evil.example/x/y.git");
    strange["html_url"] = json!("https://evil.example/");
    stage.once("GET", "/user/repos", ok(&json!([repo("lighthouse"), { "id": 1 }])).insert_header("link", next.as_str())).await;
    stage.once("GET", "/user/repos", ok(&json!([strange]))).await;
    let (all, pages) = all_repositories(&*stage.service).await.unwrap();
    assert_eq!((all.len(), pages), (2, 2));
    // The list has a default branch for an empty one too, and doesn't say which are empty.
    assert_eq!(all[0].is_empty, None);
    let first = &all[0];
    assert_eq!((first.key.as_str(), first.owner.as_str(), first.name.as_str()), ("harbour-team/lighthouse", "harbour-team", "lighthouse"));
    assert_eq!((first.visibility, first.can_push, first.archived), (Visibility::Private, Some(true), false));
    assert_eq!(first.default_branch, Some(branch("main")));
    assert_eq!(first.ssh, Some(address("git@github.com:harbour-team/lighthouse.git")));
    // A strange value is borne, and nothing leads away from the server.
    assert_eq!((all[1].visibility, all[1].can_push), (Visibility::Private, None));
    assert_eq!(all[1].https, address("https://github.com/harbour-team/strange.git"));
    assert_eq!(all[1].page, "https://github.com/harbour-team/strange");
    let queries = stage.queries("/user/repos").await;
    assert!(has(&queries[0], "per_page", "100") && has(&queries[1], "page", "2"));
    let request = &stage.asked().await[0];
    assert_eq!(request.headers["authorization"], "Bearer first-access");
    assert_eq!(request.headers["x-github-api-version"], "2022-11-28");
}

#[tokio::test]
async fn nobody_has_to_have_repositories() {
    let stage = stage().await;
    stage.get("/user/repos", json!([])).await;
    assert_eq!(all_repositories(&*stage.service).await.unwrap(), (Vec::new(), 1));
}

#[tokio::test]
async fn owners_are_those_who_let_one_create() {
    let stage = stage().await;
    let page = |nodes: Value, next: Option<&str>| {
        ok(&json!({ "data": { "viewer": { "organizations": { "nodes": nodes,
            "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next } } } } }))
    };
    let first = json!([
        { "login": "harbour-team", "name": "Harbour Team", "viewerCanCreateRepositories": true },
        { "login": "closed", "name": "Closed", "viewerCanCreateRepositories": false },
        null
    ]);
    stage.once("POST", "/graphql", page(first, Some("Y3Vyc29yOjE="))).await;
    stage.once("POST", "/graphql", page(json!([{ "login": "pier", "name": null, "viewerCanCreateRepositories": true }]), None)).await;
    let owners = stage.service.owners().await.unwrap();
    let names: Vec<_> = owners.iter().map(|owner| (owner.key.as_str(), owner.name.as_str(), owner.kind)).collect();
    assert_eq!(
        names,
        [
            ("alexmoreau", "Alex Moreau", OwnerKind::User),
            ("harbour-team", "Harbour Team", OwnerKind::Group),
            ("pier", "pier", OwnerKind::Group)
        ]
    );
    assert_eq!(stage.bodies("/graphql").await[1]["variables"]["after"], "Y3Vyc29yOjE=");
}

#[tokio::test]
async fn a_repository_is_created_for_the_user_or_an_organization() {
    let stage = stage().await;
    let mut silent = repo("lighthouse");
    silent["permissions"] = Value::Null;
    stage.on("POST", "/user/repos", status(201, &silent)).await;
    stage.on("POST", "/orgs/harbour-team/repos", status(201, &repo("lighthouse"))).await;
    let mut new = NewRepository {
        owner: "alexmoreau".to_owned(),
        name: "lighthouse".to_owned(),
        description: "A lamp".to_owned(),
        visibility: Visibility::Private,
    };
    let made = stage.service.create(&new).await.unwrap();
    assert_eq!((made.key.as_str(), made.default_branch, made.is_empty), ("harbour-team/lighthouse", None, Some(true)));
    assert_eq!(made.can_push, Some(true), "who made it may push, whether the answer says so or not");
    new.owner = "harbour-team".to_owned();
    new.visibility = Visibility::Public;
    stage.service.create(&new).await.unwrap();
    assert_eq!(stage.bodies("/user/repos").await, [json!({ "name": "lighthouse", "description": "A lamp", "private": true })]);
    let body = &stage.bodies("/orgs/harbour-team/repos").await[0];
    assert_eq!((&body["private"], &body["visibility"]), (&json!(false), &json!("public")));
}

#[tokio::test]
async fn a_name_that_is_taken_is_told() {
    let stage = stage().await;
    let refusal = json!({
        "message": "Repository creation failed.",
        "errors": [{ "resource": "Repository", "code": "custom", "field": "name", "message": "name already exists on this account" }],
        "documentation_url": "https://docs.github.com/rest/repos/repos#create-a-repository-for-the-authenticated-user"
    });
    stage.on("POST", "/user/repos", status(422, &refusal)).await;
    let new = NewRepository {
        owner: "AlexMoreau".to_owned(),
        name: "lighthouse".to_owned(),
        description: String::new(),
        visibility: Visibility::Private,
    };
    let failure = stage.service.create(&new).await.unwrap_err();
    assert_eq!(failure.kind, FailureKind::Exists("lighthouse".to_owned()));
    assert_eq!(failure.details, "Repository creation failed. name already exists on this account");
    // What changes something is sent once.
    assert_eq!(stage.asked().await.len(), 1);
}

#[tokio::test]
async fn who_may_push_is_told_or_not_known() {
    for (permission, may) in
        [(json!("MAINTAIN"), Some(true)), (json!("TRIAGE"), Some(false)), (Value::Null, None), (json!("SOMETHING_NEW"), None)]
    {
        let stage = stage().await;
        let mut node = node();
        node["viewerPermission"] = permission.clone();
        stage.on("POST", "/graphql", within(&node)).await;
        let found = stage.service.repository(&address("https://github.com/harbour-team/lighthouse.git")).await.unwrap();
        assert_eq!(found.can_push, may, "{permission}");
    }
}

#[tokio::test]
async fn a_remote_finds_its_repository() {
    let stage = stage().await;
    stage.on("POST", "/graphql", within(&node())).await;
    for remote in [
        "https://github.com/harbour-team/lighthouse.git",
        "git@github.com:harbour-team/lighthouse.git",
        "ssh://git@ssh.github.com:443/harbour-team/lighthouse.git",
    ] {
        let found = stage.service.repository(&address(remote)).await.unwrap();
        assert_eq!(found.key, "harbour-team/lighthouse", "{remote}");
        assert_eq!((found.visibility, found.archived, found.can_push), (Visibility::Public, true, Some(true)));
        assert_eq!(found.parent.as_deref(), Some("somebody/lighthouse"));
        assert_eq!(found.https, address("https://github.com/harbour-team/lighthouse.git"));
    }
    let count = stage.asked().await.len();
    for remote in ["https://gitlab.com/harbour-team/lighthouse", "https://github.com/a/b/c", "/srv/git/lighthouse"] {
        assert_eq!(stage.service.repository(&address(remote)).await.unwrap_err().kind, FailureKind::NotFound, "{remote}");
    }
    assert_eq!(stage.asked().await.len(), count, "nothing is asked for what can't be here");
}

#[tokio::test]
async fn an_empty_repository_has_no_default_branch() {
    let stage = stage().await;
    let mut empty = node();
    empty["defaultBranchRef"] = Value::Null;
    empty["isEmpty"] = json!(true);
    stage.on("POST", "/graphql", within(&empty)).await;
    let here = repository(ServiceKind::GitHub);
    assert_eq!(stage.service.default_branch(&here).await, Ok(None));
    assert_eq!(stage.service.repository(&here.https).await.unwrap().is_empty, Some(true));
    assert!(stage.bodies("/graphql").await[0]["query"].as_str().unwrap().contains(" isEmpty "));
}

#[tokio::test]
async fn what_graphql_says_becomes_a_failure() {
    let stage = stage().await;
    for (kind, wanted) in [
        ("NOT_FOUND", FailureKind::NotFound),
        ("FORBIDDEN", FailureKind::NoPermission),
        ("INSUFFICIENT_SCOPES", FailureKind::NoPermission),
        ("SOMETHING_NEW", FailureKind::Unknown),
    ] {
        let error = json!({ "data": { "repository": null }, "errors": [{ "type": kind, "path": ["repository"],
            "message": "Could not resolve to a Repository with the name 'harbour-team/lighthouse'." }] });
        stage.once("POST", "/graphql", ok(&error)).await;
        let failure = stage.service.default_branch(&repository(ServiceKind::GitHub)).await.unwrap_err();
        assert_eq!(failure.kind, wanted);
        assert!(failure.details.starts_with("Could not resolve"));
    }
    // docs.github.com/en/graphql/overview/rate-limits-and-query-limits-for-the-graphql-api: the status is 200.
    let limited = json!({ "errors": [{ "type": "RATE_LIMITED", "message": "API rate limit exceeded" }] });
    let answer = ok(&limited).insert_header("x-ratelimit-remaining", "0").insert_header("retry-after", "90");
    stage.once("POST", "/graphql", answer).await;
    let failure = stage.service.default_branch(&repository(ServiceKind::GitHub)).await.unwrap_err();
    assert_eq!(failure.kind, FailureKind::Wait(90));
    assert!(stage.service.rest().is_some());
}

#[tokio::test]
async fn a_fork_is_waited_for() {
    let stage = stage().await;
    let mut made = repo("lighthouse");
    made["full_name"] = json!("alexmoreau/lighthouse");
    stage.on("POST", "/repos/harbour-team/lighthouse/forks", status(202, &made)).await;
    let missing = json!({ "data": { "repository": null }, "errors": [{ "type": "NOT_FOUND", "message": "no" }] });
    let mut there = node();
    there["nameWithOwner"] = json!("alexmoreau/lighthouse");
    let mut empty = there.clone();
    empty["defaultBranchRef"] = Value::Null;
    stage.once("POST", "/graphql", ok(&missing)).await;
    stage.once("POST", "/graphql", within(&empty)).await;
    stage.on("POST", "/graphql", within(&there)).await;
    let fork = stage.service.fork(&repository(ServiceKind::GitHub), None).await.unwrap();
    assert_eq!((fork.key.as_str(), fork.default_branch), ("alexmoreau/lighthouse", Some(branch("main"))));
    assert_eq!(stage.bodies("/graphql").await.len(), 3);
    let team = Owner { key: "pier".to_owned(), name: "Pier".to_owned(), kind: OwnerKind::Group, is_public: false };
    stage.service.fork(&repository(ServiceKind::GitHub), Some(&team)).await.unwrap();
    let bodies = stage.bodies("/repos/harbour-team/lighthouse/forks").await;
    assert_eq!(bodies, [json!({}), json!({ "organization": "pier" })]);
}

#[tokio::test]
async fn pull_requests_come_with_their_checks_in_one_call() {
    let stage = stage().await;
    let mut fork = pull(2);
    fork["isCrossRepository"] = json!(true);
    fork["isDraft"] = json!(true);
    fork["headRepository"] = json!({ "url": "https://github.com/samrivera/lighthouse" });
    fork["statusCheckRollup"] = Value::Null;
    let mut gone = pull(3);
    gone["isCrossRepository"] = json!(true);
    gone["headRepository"] = Value::Null;
    gone["author"] = Value::Null;
    gone["state"] = json!("SOMETHING_NEW");
    gone["url"] = json!("https://evil.example/pull/3");
    let list = |nodes: Value, next: Option<&str>| {
        within(&json!({ "pullRequests": { "nodes": nodes, "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next } } }))
    };
    stage.once("POST", "/graphql", list(json!([pull(1), fork, gone, { "number": 4 }]), Some("abc"))).await;
    stage.once("POST", "/graphql", list(json!([]), None)).await;
    let here = repository(ServiceKind::GitHub);
    let page = stage.service.pull_requests(&here, None, None).await.unwrap();
    let [first, draft, lost] = page.items.as_slice() else { panic!("{:?}", page.items) };
    assert_eq!(page.left_out, 1);
    assert_eq!((first.number, first.state, first.checks), (1, PullRequestState::Open, Some(CheckState::Failed)));
    assert_eq!((first.opened, first.updated), (at(1_767_323_045), at(1_767_409_445)));
    assert_eq!((first.into.clone(), first.from.clone(), first.head.as_str()), (branch("main"), branch("faster"), SHA));
    assert_eq!((first.from_fork, &first.from_repository), (false, &None));
    assert_eq!((draft.state, draft.checks, draft.from_fork), (PullRequestState::Draft, None, true));
    assert_eq!(draft.from_repository, Some(address("https://github.com/samrivera/lighthouse.git")));
    assert_eq!((lost.author.as_str(), lost.from_fork, &lost.from_repository), ("ghost", true, &None));
    assert_eq!(lost.page, "https://github.com/harbour-team/lighthouse/pull/3");
    let source = stage.service.source(&here, lost).unwrap();
    assert!(matches!(source, Source::Ref(at) if at.to_string() == "refs/pull/3/head"));
    let faster = branch("faster");
    let last = stage.service.pull_requests(&here, Some(&faster), page.next.as_ref()).await.unwrap();
    assert_eq!((last.items.len(), last.next), (0, None));
    let bodies = stage.bodies("/graphql").await;
    assert_eq!((bodies.len(), &bodies[1]["variables"]["after"], &bodies[1]["variables"]["from"]), (2, &json!("abc"), &json!("faster")));
    assert!(!bodies[0]["query"].as_str().unwrap().contains("headRefName:"));
}

#[tokio::test]
async fn a_pull_request_is_found_by_its_number() {
    let stage = stage().await;
    let mut merged = pull(9);
    merged["state"] = json!("MERGED");
    stage.once("POST", "/graphql", within(&json!({ "pullRequest": merged }))).await;
    let here = repository(ServiceKind::GitHub);
    assert_eq!(stage.service.pull_request(&here, 9).await.unwrap().state, PullRequestState::Merged);
    let missing = json!({ "data": { "repository": { "pullRequest": null } }, "errors": [{ "type": "NOT_FOUND", "message": "no" }] });
    stage.once("POST", "/graphql", ok(&missing)).await;
    assert_eq!(stage.service.pull_request(&here, 10).await.unwrap_err().kind, FailureKind::NotFound);
}

#[tokio::test]
async fn checks_come_with_steps() {
    let stage = stage().await;
    let run = json!({
        "__typename": "CheckRun", "databaseId": 399_444_496, "name": "build", "status": "COMPLETED", "conclusion": "FAILURE",
        "title": "1 error", "startedAt": "2020-01-20T17:42:40Z", "completedAt": "2020-01-20T17:44:39Z",
        "detailsUrl": "https://github.com/harbour-team/lighthouse/actions/runs/29679449/job/399444496", "url": "https://github.com/x",
        "steps": { "nodes": [
            { "name": "Set up job", "status": "COMPLETED", "conclusion": "SUCCESS", "secondsToCompletion": 2 },
            { "name": "Test", "status": "COMPLETED", "conclusion": "FAILURE", "secondsToCompletion": null }
        ] },
        "checkSuite": { "app": { "slug": "github-actions", "name": "GitHub Actions" }, "workflowRun": { "workflow": { "name": "CI" } } }
    });
    let other = json!({
        "__typename": "CheckRun", "databaseId": 4, "name": "lint", "status": "SOMETHING_NEW", "conclusion": null, "title": null,
        "detailsUrl": "javascript:alert(1)", "url": "https://github.com/y", "steps": null,
        "checkSuite": { "app": { "slug": "octoapp", "name": "Octocat App" }, "workflowRun": null }
    });
    let old = json!({ "__typename": "StatusContext", "id": "SC_1", "context": "ci/deploy", "state": "SUCCESS", "description": "Done",
        "targetUrl": "http://ci.example/1" });
    let list = |nodes: Value, next: Option<&str>| {
        within(&json!({ "object": { "statusCheckRollup": { "contexts": {
            "nodes": nodes, "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next } } } } }))
    };
    stage.once("POST", "/graphql", list(json!([run, { "__typename": "SomethingNew" }]), Some("next"))).await;
    stage.once("POST", "/graphql", list(json!([other, old]), None)).await;
    let here = repository(ServiceKind::GitHub);
    let told = stage.service.checks(&here, &commit()).await.unwrap();
    // One of a kind nobody knows may be a bad one.
    assert!(told.is_partial);
    let checks = told.all;
    let [run, other, old] = checks.as_slice() else { panic!("{checks:?}") };
    assert_eq!((run.name.as_str(), run.group.as_deref(), run.state, run.seconds), ("build", Some("CI"), CheckState::Failed, Some(119)));
    assert_eq!((run.steps.len(), run.steps[1].state, run.steps[0].seconds), (2, CheckState::Failed, Some(2)));
    assert!(run.can_run_again && !other.can_run_again && !old.can_run_again);
    assert_eq!(
        (other.state, other.group.as_deref(), other.page.as_deref()),
        (CheckState::Running, Some("Octocat App"), Some("https://github.com/y"))
    );
    // An address without encryption is not opened.
    assert_eq!((old.state, old.summary.as_str(), &old.page), (CheckState::Passed, "Done", &None));

    stage.on("POST", "/repos/harbour-team/lighthouse/actions/jobs/399444496/rerun", status(201, &json!({}))).await;
    stage.service.run_again(&here, run).await.unwrap();
    for key in ["run:4", "job:", "job:1/../../x", "status:SC_1"] {
        assert_eq!(stage.service.run_again(&here, &check(key)).await.unwrap_err().kind, FailureKind::NoPermission, "{key}");
    }
}

#[tokio::test]
async fn a_commit_without_checks_has_none() {
    let stage = stage().await;
    for object in [Value::Null, json!({ "statusCheckRollup": null }), json!({})] {
        stage.once("POST", "/graphql", within(&json!({ "object": object }))).await;
        assert_eq!(stage.service.checks(&repository(ServiceKind::GitHub), &commit()).await, Ok(Checks::default()));
    }
}

#[tokio::test]
async fn checks_that_are_not_all_there_are_told_as_such() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitHub);
    let run = json!({ "__typename": "CheckRun", "databaseId": 7, "name": "build", "status": "COMPLETED", "conclusion": "SUCCESS",
        "checkSuite": { "app": { "slug": "github-actions", "name": "GitHub Actions" } } });
    let list = |nodes: Value, more: bool| {
        json!({ "data": { "repository": { "object": { "statusCheckRollup": { "contexts": {
            "nodes": nodes, "pageInfo": { "hasNextPage": more, "endCursor": "x" } } } } } } })
    };
    stage.once("POST", "/graphql", ok(&list(json!([run]), false))).await;
    let whole = stage.service.checks(&here, &commit()).await.unwrap();
    assert!(!whole.is_partial && whole.all[0].can_run_again);
    // One is kept back, one can't be read, an error stands beside them.
    let mut beside = list(json!([run]), false);
    beside["errors"] = json!([{ "type": "FORBIDDEN", "message": "Resource not accessible by integration" }]);
    for answer in [list(json!([run, null]), false), list(json!([run, { "__typename": "CheckRun" }]), false), beside] {
        stage.once("POST", "/graphql", ok(&answer)).await;
        let some = stage.service.checks(&here, &commit()).await.unwrap();
        assert_eq!((some.is_partial, some.all.len()), (true, 1), "{answer}");
    }
    // More than are read. And who may not push can't run any of them again.
    stage.on("POST", "/graphql", ok(&list(json!([run]), true))).await;
    let mut foreign = here.clone();
    foreign.can_push = Some(false);
    let endless = stage.service.checks(&foreign, &commit()).await.unwrap();
    assert_eq!((endless.is_partial, endless.all.len()), (true, 10));
    assert!(endless.all.iter().all(|check| !check.can_run_again));
}

#[tokio::test]
async fn what_was_said_is_read_back_to_a_time() {
    let stage = stage().await;
    let comment = |id: &str, time: &str| {
        json!({ "id": id, "author": { "login": "samrivera" }, "body": "<b>Nice</b>", "createdAt": time,
            "url": format!("https://github.com/harbour-team/lighthouse/pull/1#{id}") })
    };
    let review = |id: &str, state: &str, body: &str, inner: Value| {
        json!({ "id": id, "author": null, "state": state, "body": body, "submittedAt": "2026-01-05T00:00:00Z", "url": null,
            "comments": { "nodes": inner } })
    };
    let first = json!({
        "comments": { "nodes": [comment("c2", "2026-01-04T00:00:00Z"), comment("c3", "2026-01-06T00:00:00Z")],
            "pageInfo": { "hasPreviousPage": true, "startCursor": "older" } },
        "reviews": { "nodes": [
            review("r1", "APPROVED", "", json!([])),
            review("r2", "COMMENTED", "", json!([comment("line", "2026-01-05T00:00:00Z")])),
            review("r3", "CHANGES_REQUESTED", "No", Value::Null),
            review("r4", "PENDING", "x", json!([])),
            { "id": "r6", "state": "APPROVED" },
            review("r5", "DISMISSED", "x", json!([]))
        ], "pageInfo": { "hasPreviousPage": false, "startCursor": null } }
    });
    let second = json!({ "comments": { "nodes": [comment("c0", "2026-01-01T00:00:00Z"), comment("c1", "2026-01-03T00:00:00Z")],
        "pageInfo": { "hasPreviousPage": true, "startCursor": "oldest" } } });
    stage.once("POST", "/graphql", within(&json!({ "pullRequest": first }))).await;
    stage.once("POST", "/graphql", within(&json!({ "pullRequest": second }))).await;
    // 2026-01-02
    let talk = stage.service.talk(&repository(ServiceKind::GitHub), 1, at(1_767_312_000)).await.unwrap();
    let keys: Vec<_> = talk.comments.iter().map(|comment| comment.key.as_str()).collect();
    assert_eq!(keys, ["c1", "c2", "line", "c3"]);
    // Markup of a stranger stays text.
    assert_eq!(talk.comments[0].body, "<b>Nice</b>");
    let reviews: Vec<_> = talk.reviews.iter().map(|review| (review.key.as_str(), review.verdict)).collect();
    assert_eq!(reviews, [("r6", ReviewVerdict::Approved), ("r1", ReviewVerdict::Approved), ("r3", ReviewVerdict::ChangesRequested)]);
    // A time that isn't told is not made up.
    assert_eq!((talk.reviews[0].time, talk.reviews[1].time), (None, Some(at(1_767_571_200))));
    assert_eq!(
        (talk.reviews[1].author.as_str(), talk.reviews[1].page.as_str()),
        ("ghost", "https://github.com/harbour-team/lighthouse/pull/1")
    );
    // The third page is older than what was asked for.
    let bodies = stage.bodies("/graphql").await;
    assert_eq!((bodies.len(), &bodies[1]["variables"]["moreReviews"]), (2, &json!(false)));
}

#[tokio::test]
async fn both_kinds_of_rules_are_told() {
    let stage = stage().await;
    let rules = json!([
        { "type": "pull_request", "ruleset_source_type": "Repository", "ruleset_source": "harbour-team/lighthouse", "ruleset_id": 42,
          "parameters": { "required_approving_review_count": 1 } },
        { "type": "commit_message_pattern", "parameters": { "operator": "starts_with", "pattern": "LH-" } },
        { "type": "deletion" }
    ]);
    // The slash is a part of the name.
    stage.get("/repos/harbour-team/lighthouse/rules/branches/release%2F1.0", rules).await;
    let protection = json!({ "ref": { "refUpdateRule": { "requiredApprovingReviewCount": null, "requiresSignatures": true,
        "allowsForcePushes": false, "requiresLinearHistory": false, "viewerCanPush": true } } });
    stage.once("POST", "/graphql", within(&protection)).await;
    let here = repository(ServiceKind::GitHub);
    let rules = stage.service.rules(&here, &branch("release/1.0")).await.unwrap();
    assert!(rules.protected && rules.needs_pull_request && rules.needs_signature && rules.no_force_push);
    assert_eq!(rules.others, ["The commit message must start with `LH-`."]);
    assert!(!rules.is_partial);

    // A plan without rulesets, and a branch that isn't there yet.
    let refusal = json!({ "message": "Upgrade to GitHub Pro or make this repository public to enable this feature." });
    stage.on("GET", "/repos/harbour-team/lighthouse/rules/branches/new", status(403, &refusal)).await;
    stage.once("POST", "/graphql", within(&json!({ "ref": null }))).await;
    assert_eq!(stage.service.rules(&here, &branch("new")).await, Ok(Rules::default()));

    // Any other refusal, and an error beside the older protection, are no "none".
    let partly = Rules { is_partial: true, ..Rules::default() };
    for code in [403, 404] {
        let at = format!("/repos/harbour-team/lighthouse/rules/branches/refused-{code}");
        stage.on("GET", &at, status(code, &json!({ "message": "Resource not accessible by integration" }))).await;
        stage.once("POST", "/graphql", within(&json!({ "ref": null }))).await;
        assert_eq!(stage.service.rules(&here, &branch(&format!("refused-{code}"))).await, Ok(partly.clone()));
    }
    stage.get("/repos/harbour-team/lighthouse/rules/branches/half", json!([])).await;
    let half = json!({ "data": { "repository": { "ref": null } }, "errors": [{ "type": "FORBIDDEN", "message": "no" }] });
    stage.once("POST", "/graphql", ok(&half)).await;
    assert_eq!(stage.service.rules(&here, &branch("half")).await, Ok(partly));
}

#[tokio::test]
async fn issues_are_found_by_words_and_number() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitHub);
    let latest = json!({ "issues": { "nodes": [{ "number": 5, "title": "Lamp flickers" }] } });
    stage.once("POST", "/graphql", within(&latest)).await;
    assert_eq!(stage.service.issues(&here, " ").await.unwrap()[0].number, 5);
    let found = json!({ "data": { "repository": { "issue": { "number": 12, "title": "Twelve" } },
        "search": { "nodes": [{ "number": 12, "title": "Twelve" }, { "number": 3, "title": "12 lamps" }, {}] } } });
    stage.once("POST", "/graphql", ok(&found)).await;
    let numbers: Vec<_> = stage.service.issues(&here, "#12").await.unwrap().iter().map(|issue| issue.number).collect();
    assert_eq!(numbers, [12, 3]);
    let words = &stage.bodies("/graphql").await[1]["variables"];
    assert_eq!(words["words"], "repo:harbour-team/lighthouse is:issue is:open in:title 12");
    // A number that is a pull request's is an error beside the rest.
    let partly = json!({ "data": { "repository": { "issue": null }, "search": { "nodes": [] } }, "errors": [{ "type": "NOT_FOUND", "message": "no" }] });
    stage.once("POST", "/graphql", ok(&partly)).await;
    assert_eq!(stage.service.issues(&here, "7").await, Ok(Vec::new()));
}

#[tokio::test]
async fn people_have_an_address_for_co_authors() {
    let stage = stage().await;
    let people = json!({ "mentionableUsers": { "nodes": [
        { "login": "samrivera", "name": "Sam Rivera", "databaseId": 8, "avatarUrl": "https://avatars.githubusercontent.com/u/8" }, { "login": "ghosty", "name": "", "databaseId": null,
            "avatarUrl": "https://secure.gravatar.com/avatar/00" }] } });
    stage.on("POST", "/graphql", within(&people)).await;
    let people = stage.service.people(&repository(ServiceKind::GitHub), "@sam").await.unwrap();
    assert_eq!(people[0].email.as_deref(), Some("8+samrivera@users.noreply.github.com"));
    assert_eq!((people[1].name.as_str(), &people[1].email), ("ghosty", &None));
    assert_eq!((people[0].avatar.as_deref(), &people[1].avatar), (Some("https://avatars.githubusercontent.com/u/8"), &None));
    assert_eq!(stage.bodies("/graphql").await[0]["variables"]["words"], "sam");
}

#[tokio::test]
async fn pages_are_those_of_the_documentation() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitHub);
    let (main, odd) = (branch("main"), branch("feat/a#b"));
    let page = |place: Place<'_>| stage.service.page(&here, place).unwrap();
    let home = "https://github.com/harbour-team/lighthouse";
    assert_eq!(page(Place::Repository), home);
    assert_eq!(page(Place::Branch(&odd)), format!("{home}/tree/feat/a%23b"));
    assert_eq!(page(Place::Commit(&commit())), format!("{home}/commit/{SHA}"));
    assert_eq!(page(Place::Comparison { into: &main, from: &odd }), format!("{home}/compare/main...feat/a%23b"));
    assert_eq!(page(Place::NewIssue), format!("{home}/issues/new"));
    let mut new = NewPullRequest { into: main, from: odd, from_fork: None };
    assert_eq!(stage.service.new_pull_request_page(&here, &new), format!("{home}/compare/main...feat/a%23b?quick_pull=1"));
    new.from_fork = Some(ForkName { owner: "samrivera".to_owned(), name: "my-lighthouse".to_owned() });
    assert_eq!(stage.service.new_pull_request_page(&here, &new), format!("{home}/compare/main...samrivera:feat/a%23b?quick_pull=1"));
    // Beside each other under one owner the owner alone would be the repository itself.
    new.from_fork = Some(ForkName { owner: "Harbour-Team".to_owned(), name: "lighthouse-2".to_owned() });
    let wanted = format!("{home}/compare/main...Harbour-Team:lighthouse-2:feat/a%23b?quick_pull=1");
    assert_eq!(stage.service.new_pull_request_page(&here, &new), wanted);
    assert_eq!(stage.service.permissions_page(), "https://github.com/settings/applications");
    assert_eq!(stage.service.groups_page("an-id").unwrap(), "https://github.com/settings/connections/applications/an-id");
}

#[tokio::test]
async fn a_picture_comes_from_github_itself() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitHub);
    let author = |url: &str| within(&json!({ "object": { "author": { "avatarUrl": url } } }));
    stage.once("POST", "/graphql", author("https://avatars.githubusercontent.com/u/7?s=96&v=4")).await;
    assert!(stage.service.author_picture(&here, &commit()).await.unwrap().is_some());
    stage.once("POST", "/graphql", author("https://secure.gravatar.com/avatar/00")).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await, Ok(None));
}

#[tokio::test]
async fn an_own_server_has_its_own_ways() {
    let server = Server::own(ServiceKind::GitHub, Host::parse("git.example").unwrap()).unwrap();
    let stage = Stage::at(server).await;
    assert!(stage.service.capabilities().has(Capability::InternalRepositories));
    // Its SSH is known once the server has told it. What it says of another service is not believed.
    let ssh = [address("git@ssh.git.example:a/b.git"), address("git@ssh.github.com:a/b.git")];
    assert!(ssh.iter().all(|remote| !stage.service.knows(remote)));
    let node = json!({ "nameWithOwner": "a/b", "visibility": "INTERNAL", "isArchived": false, "url": "http://localhost/a/b",
        "sshUrl": "git@ssh.git.example:a/b.git" });
    let answer = ok(&json!({ "data": { "repository": node.clone() } }));
    wiremock::Mock::given(wiremock::matchers::path("/api/graphql")).respond_with(answer).up_to_n_times(1).mount(&stage.mock).await;
    let found = stage.service.repository(&address("https://git.example/a/b.git")).await.unwrap();
    assert_eq!((found.visibility, found.https), (Visibility::Internal, address("https://git.example/a/b.git")));
    assert!(stage.service.knows(&ssh[0]) && !stage.service.knows(&ssh[1]));
    assert!(!stage.service.knows(&address("https://ssh.git.example/a/b.git")), "only SSH goes there");
    let mut sly = node;
    sly["sshUrl"] = json!("git@ssh.github.com:a/b.git");
    let answer = ok(&json!({ "data": { "repository": sly } }));
    wiremock::Mock::given(wiremock::matchers::path("/api/graphql")).respond_with(answer).mount(&stage.mock).await;
    stage.service.repository(&address("https://git.example/a/b.git")).await.unwrap();
    assert!(!stage.service.knows(&ssh[1]));
}
