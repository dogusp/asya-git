//! GitLab. The samples are from docs.gitlab.com/api (2026-12-31), with made-up values; see `common`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use asya_for_git_auth::Server;
use asya_for_git_model::{
    Capability, CheckState, FailureKind, ForkName, Host, NewPullRequest, NewRepository, Owner, OwnerKind, PullRequestState, ReviewVerdict,
    Rules, ServiceKind, Visibility,
};
use asya_for_git_services::{Checks, Place, Source};
use common::{OTHER_SHA, SHA, Stage, address, all_repositories, at, branch, check, commit, has, ok, repository, status};
use serde_json::{Value, json};
use wiremock::{
    Mock, ResponseTemplate,
    matchers::{path, query_param},
};

const HERE: &str = "/projects/harbour-team%2Fcoast%2Flighthouse";

async fn stage() -> Stage {
    Stage::of(ServiceKind::GitLab).await
}

fn project() -> Value {
    json!({
        "id": 4, "description": null, "name": "Lighthouse", "path": "lighthouse", "path_with_namespace": "harbour-team/coast/lighthouse",
        "default_branch": "main", "visibility": "internal", "archived": false, "empty_repo": false,
        "ssh_url_to_repo": "git@gitlab.com:harbour-team/coast/lighthouse.git",
        "http_url_to_repo": "https://gitlab.com/harbour-team/coast/lighthouse.git",
        "web_url": "https://gitlab.com/harbour-team/coast/lighthouse", "import_status": "none", "import_error": null,
        "forked_from_project": { "id": 3, "path_with_namespace": "somebody/lighthouse" },
        "permissions": { "project_access": { "access_level": 10, "notification_level": 3 },
            "group_access": { "access_level": 50, "notification_level": 3 } }
    })
}

fn merge(number: u64) -> Value {
    json!({
        "iid": number.to_string(), "title": "Turn the lamp faster", "description": null, "author": { "username": "samrivera" },
        "createdAt": "2026-01-02T03:04:05Z", "updatedAt": "2026-01-03T03:04:05Z", "state": "opened", "draft": false,
        "sourceBranch": "faster", "targetBranch": "main", "diffHeadSha": SHA,
        "webUrl": format!("https://gitlab.com/harbour-team/coast/lighthouse/-/merge_requests/{number}"),
        "sourceProjectId": 4, "targetProjectId": 4,
        "sourceProject": { "httpUrlToRepo": "https://gitlab.com/harbour-team/coast/lighthouse.git" }, "headPipeline": { "status": "RUNNING" }
    })
}

/// GraphQL stands beside the version of the other API.
async fn graphql(stage: &Stage, answer: ResponseTemplate) {
    Mock::given(path("/api/graphql")).respond_with(answer).up_to_n_times(1).mount(&stage.mock).await;
}

fn within(project: &Value) -> ResponseTemplate {
    ok(&json!({ "data": { "project": project } }))
}

#[tokio::test]
async fn projects_come_page_by_page() {
    let stage = stage().await;
    let next = format!("<{}/api/v4/projects?id_after=4>; rel=\"next\"", stage.mock.uri());
    let mut strange = project();
    strange["empty_repo"] = json!(true);
    strange["visibility"] = json!("something-new");
    strange["permissions"] = json!({ "project_access": null, "group_access": null });
    // A group the project is shared with is in neither level, so it is asked. The last one isn't told at all.
    let named = |id: u64, name: &str| {
        let mut project = strange.clone();
        project["id"] = json!(id);
        project["path_with_namespace"] = json!(name);
        project
    };
    let others = json!([named(5, "a/no"), named(6, "a/shared"), named(7, "a/untold"), { "id": 9 }]);
    let may = |name: &str, may: bool| json!({ "fullPath": name, "userPermissions": { "pushCode": may } });
    let told = json!({ "data": { "projects": { "nodes": [may("a/no", false), may("a/shared", true)] } } });
    graphql(&stage, ok(&told)).await;
    stage.once("GET", "/projects", ok(&json!([project()])).insert_header("link", next.as_str())).await;
    stage.once("GET", "/projects", ok(&others)).await;
    let (all, pages) = all_repositories(&*stage.service).await.unwrap();
    assert_eq!((all.len(), pages), (4, 2));
    assert_eq!(
        (all[0].key.as_str(), all[0].owner.as_str(), all[0].name.as_str()),
        ("harbour-team/coast/lighthouse", "harbour-team/coast", "lighthouse")
    );
    assert_eq!((all[0].visibility, all[0].can_push), (Visibility::Internal, Some(true)));
    assert_eq!(all[0].parent.as_deref(), Some("somebody/lighthouse"));
    assert_eq!((all[1].visibility, &all[1].default_branch, all[1].is_empty), (Visibility::Private, &None, Some(true)));
    assert_eq!(all[0].is_empty, Some(false));
    let may_push: Vec<_> = all.iter().map(|project| (project.name.as_str(), project.can_push)).collect();
    assert_eq!(may_push, [("lighthouse", Some(true)), ("no", Some(false)), ("shared", Some(true)), ("untold", None)]);
    let asked = stage.asked().await;
    let questions: Vec<Value> =
        asked.iter().filter(|it| it.url.path() == "/api/graphql").map(|it| it.body_json::<Value>().unwrap()["variables"].clone()).collect();
    assert_eq!(questions, [json!({ "ids": ["gid://gitlab/Project/5", "gid://gitlab/Project/6", "gid://gitlab/Project/7"] })]);
    let queries = stage.queries("/projects").await;
    assert!(has(&queries[0], "membership", "true") && has(&queries[0], "pagination", "keyset") && has(&queries[1], "id_after", "4"));
    assert_eq!(stage.asked().await[0].headers["authorization"], "Bearer first-access");
    stage.get("/projects", json!([])).await;
    assert_eq!(all_repositories(&*stage.service).await.unwrap(), (Vec::new(), 1));
}

#[tokio::test]
async fn owners_follow_the_rules_of_each_group() {
    let stage = stage().await;
    let group = |id: u64, level: Value| json!({ "id": id, "full_path": format!("group-{id}"), "full_name": format!("Group {id}"), "project_creation_level": level });
    let lists = [
        (
            "30",
            json!([
                group(1, json!("developer")),
                group(2, json!("maintainer")),
                group(3, json!("maintainer")),
                group(4, json!("noone")),
                group(5, Value::Null)
            ]),
        ),
        ("40", json!([group(2, json!("maintainer"))])),
    ];
    for (level, list) in lists {
        let mock = Mock::given(path("/api/v4/groups")).and(query_param("min_access_level", level));
        mock.respond_with(ok(&list)).expect(1).mount(&stage.mock).await;
    }
    let owners = stage.service.owners().await.unwrap();
    let keys: Vec<_> = owners.iter().map(|owner| (owner.key.as_str(), owner.kind)).collect();
    assert_eq!(
        keys,
        [("user", OwnerKind::User), ("group:1", OwnerKind::Group), ("group:2", OwnerKind::Group), ("group:5", OwnerKind::Group)]
    );
}

#[tokio::test]
async fn a_project_is_created() {
    let stage = stage().await;
    // The answer to this call has no `permissions`.
    let mut made = project();
    made.as_object_mut().unwrap().remove("permissions");
    stage.once("POST", "/projects", status(201, &made)).await;
    let taken = json!({ "message": { "name": ["has already been taken"], "path": ["has already been taken"] } });
    stage.on("POST", "/projects", status(400, &taken)).await;
    let mut new = NewRepository {
        owner: "group:42".to_owned(),
        name: "Lighthouse".to_owned(),
        description: "A lamp".to_owned(),
        visibility: Visibility::Internal,
    };
    let made = stage.service.create(&new).await.unwrap();
    assert_eq!((made.default_branch, made.is_empty, made.can_push), (None, Some(true), Some(true)));
    assert_eq!(stage.service.create(&new).await.unwrap_err().kind, FailureKind::Exists("Lighthouse".to_owned()));
    new.owner = "somewhere".to_owned();
    assert_eq!(stage.service.create(&new).await.unwrap_err().kind, FailureKind::NotFound);
    let bodies = stage.bodies("/projects").await;
    assert_eq!(bodies.len(), 2);
    assert_eq!(bodies[0], json!({ "name": "Lighthouse", "description": "A lamp", "visibility": "internal", "namespace_id": 42 }));
}

#[tokio::test]
async fn a_remote_finds_its_project() {
    let stage = stage().await;
    stage.get(HERE, project()).await;
    for remote in [
        "https://gitlab.com/harbour-team/coast/lighthouse.git",
        "git@gitlab.com:harbour-team/coast/lighthouse.git",
        "ssh://git@altssh.gitlab.com:443/harbour-team/coast/lighthouse.git",
    ] {
        assert_eq!(stage.service.repository(&address(remote)).await.unwrap().key, "harbour-team/coast/lighthouse", "{remote}");
    }
    assert_eq!(stage.service.default_branch(&repository(ServiceKind::GitLab)).await, Ok(Some(branch("main"))));
    let elsewhere = address("https://github.com/harbour-team/lighthouse");
    assert_eq!(stage.service.repository(&elsewhere).await.unwrap_err().kind, FailureKind::NotFound);
}

#[tokio::test]
async fn an_own_server_tells_where_it_takes_ssh() {
    let stage = Stage::at(Server::own(ServiceKind::GitLab, Host::parse("git.example").unwrap()).unwrap()).await;
    let remote = address("ssh://git@ssh.example:2222/harbour-team/coast/lighthouse.git");
    assert!(!stage.service.knows(&remote));
    let mut project = project();
    project["ssh_url_to_repo"] = json!("ssh://git@ssh.example:2222/harbour-team/coast/lighthouse.git");
    stage.get("/projects", json!([project])).await;
    stage.get(HERE, project).await;
    all_repositories(&*stage.service).await.unwrap();
    assert_eq!(stage.service.repository(&remote).await.unwrap().key, "harbour-team/coast/lighthouse");
}

#[tokio::test]
async fn a_fork_is_waited_for() {
    let stage = stage().await;
    let state = |state: &str, error: Value| {
        let mut project = project();
        project["path_with_namespace"] = json!("alexmoreau/lighthouse");
        project["import_status"] = json!(state);
        project["import_error"] = error;
        project
    };
    stage.on("POST", &format!("{HERE}/fork"), status(201, &state("scheduled", Value::Null))).await;
    let fork = "/projects/alexmoreau%2Flighthouse";
    stage.once("GET", fork, ok(&state("started", Value::Null))).await;
    stage.once("GET", fork, ok(&state("finished", Value::Null))).await;
    stage.get(fork, state("failed", json!("No space\nleft"))).await;
    let here = repository(ServiceKind::GitLab);
    assert_eq!(stage.service.fork(&here, None).await.unwrap().key, "alexmoreau/lighthouse");
    let to = Owner { key: "group:42".to_owned(), name: "x".to_owned(), kind: OwnerKind::Group, is_public: false };
    let failure = stage.service.fork(&here, Some(&to)).await.unwrap_err();
    assert_eq!(failure.details, "No space left");
    assert_eq!(stage.bodies(&format!("{HERE}/fork")).await, [json!({}), json!({ "namespace_id": 42 })]);
}

#[tokio::test]
async fn merge_requests_come_with_their_pipeline_in_one_call() {
    let stage = stage().await;
    let mut fork = merge(2);
    fork["sourceProjectId"] = json!(9);
    fork["draft"] = json!(true);
    fork["sourceProject"] = json!({ "httpUrlToRepo": "https://gitlab.com/samrivera/lighthouse.git" });
    fork["headPipeline"] = Value::Null;
    let mut gone = merge(3);
    gone["sourceProjectId"] = Value::Null;
    gone["sourceProject"] = Value::Null;
    gone["state"] = json!("locked");
    // For a moment after it was opened its commit isn't told: the branch has it. One whose branch is gone too is counted.
    let mut fresh = merge(4);
    fresh["diffHeadSha"] = Value::Null;
    let mut lost = fresh.clone();
    lost["iid"] = json!("5");
    lost["sourceBranch"] = json!("gone");
    stage.get("/projects/4/repository/branches/faster", json!({ "name": "faster", "commit": { "id": OTHER_SHA } })).await;
    let list = |nodes: Value, next: Option<&str>| {
        within(&json!({ "mergeRequests": { "nodes": nodes, "pageInfo": { "hasNextPage": next.is_some(), "endCursor": next } } }))
    };
    graphql(&stage, list(json!([merge(1), fork, gone, fresh, lost]), Some("abc"))).await;
    graphql(&stage, list(json!([]), None)).await;
    graphql(&stage, within(&json!({ "mergeRequests": null }))).await;
    graphql(&stage, within(&Value::Null)).await;
    let here = repository(ServiceKind::GitLab);
    let page = stage.service.pull_requests(&here, None, None).await.unwrap();
    let [first, draft, lost, fresh] = page.items.as_slice() else { panic!("{:?}", page.items) };
    assert_eq!((fresh.number, fresh.head.as_str(), page.left_out), (4, OTHER_SHA, 1));
    assert_eq!((first.number, first.state, first.checks, first.from_fork), (1, PullRequestState::Open, Some(CheckState::Running), false));
    assert_eq!((draft.state, draft.checks, draft.from_fork), (PullRequestState::Draft, None, true));
    assert_eq!(draft.from_repository, Some(address("https://gitlab.com/samrivera/lighthouse.git")));
    assert_eq!((lost.state, lost.from_fork, &lost.from_repository), (PullRequestState::Open, true, &None));
    let source = stage.service.source(&here, lost).unwrap();
    assert!(matches!(source, Source::Ref(name) if name.to_string() == "refs/merge-requests/3/head"));
    let faster = branch("faster");
    assert_eq!(
        stage.service.pull_requests(&here, Some(&faster), page.next.as_ref()).await.unwrap().items,
        [] as [asya_for_git_model::PullRequest; 0]
    );
    // Switched off, and not to be seen.
    assert!(stage.service.pull_requests(&here, None, None).await.unwrap().items.is_empty());
    assert_eq!(stage.service.pull_requests(&here, None, None).await.unwrap_err().kind, FailureKind::NotFound);
    let asked = stage.asked().await;
    let body: Value = asked.iter().filter(|it| it.url.path() == "/api/graphql").nth(1).unwrap().body_json().unwrap();
    assert_eq!(body["variables"], json!({ "path": "harbour-team/coast/lighthouse", "after": "abc", "from": ["faster"] }));
}

#[tokio::test]
async fn an_error_beside_nothing_is_the_answer() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    let answer = |field: &str| ok(&json!({ "data": { "project": { field: null } }, "errors": [{ "message": "Timeout on validation" }] }));
    graphql(&stage, answer("mergeRequests")).await;
    graphql(&stage, answer("mergeRequest")).await;
    let list = stage.service.pull_requests(&here, None, None).await.unwrap_err();
    let one = stage.service.pull_request(&here, 1).await.unwrap_err();
    for failure in [list, one] {
        assert_eq!((failure.kind, failure.details.as_str()), (FailureKind::Unknown, "Timeout on validation"));
    }
}

#[tokio::test]
async fn a_merge_request_is_found_by_its_number() {
    let stage = stage().await;
    let mut merged = merge(9);
    merged["state"] = json!("merged");
    graphql(&stage, within(&json!({ "mergeRequest": merged }))).await;
    graphql(&stage, within(&json!({ "mergeRequest": null }))).await;
    let here = repository(ServiceKind::GitLab);
    assert_eq!(stage.service.pull_request(&here, 9).await.unwrap().state, PullRequestState::Merged);
    assert_eq!(stage.service.pull_request(&here, 10).await.unwrap_err().kind, FailureKind::NotFound);
}

#[tokio::test]
async fn jobs_and_other_statuses_are_checks() {
    let stage = stage().await;
    let pipeline = |id: u64, source: &str| json!({ "id": id, "status": "pending", "source": source, "ref": "main", "sha": SHA });
    stage.get(&format!("{HERE}/pipelines"), json!([pipeline(48, "push"), pipeline(47, "push"), pipeline(46, "web")])).await;
    let job = |id: u64, status: &str, may_fail: bool| {
        json!({ "id": id, "name": "rspec", "stage": "test", "status": status, "duration": 192.4, "allow_failure": may_fail,
            "failure_reason": "script_failure", "web_url": format!("https://gitlab.com/harbour-team/coast/lighthouse/-/jobs/{id}") })
    };
    stage
        .get(&format!("{HERE}/pipelines/48/jobs"), json!([job(7, "failed", false), job(8, "failed", true), job(9, "running", false)]))
        .await;
    stage.on("GET", &format!("{HERE}/pipelines/46/jobs"), status(403, &json!({ "message": "403 Forbidden" }))).await;
    let told = |id: u64, pipeline: u64, name: &str, state: &str| {
        json!({ "id": id, "pipeline_id": pipeline, "ref": "main", "name": name, "status": state, "description": "Fine", "allow_failure": false, "sha": SHA,
            "target_url": "https://ci.example/1", "started_at": "2016-01-19T08:40:25.934Z", "finished_at": "2016-01-19T08:42:25.934Z" })
    };
    stage
        .get(
            &format!("{HERE}/repository/commits/{SHA}/statuses"),
            json!([
                told(3, 47, "rspec", "failed"),
                told(5, 46, "web job", "failed"),
                told(7, 48, "rspec", "failed"),
                told(90, 48, "deploy", "success")
            ]),
        )
        .await;
    let here = repository(ServiceKind::GitLab);
    let checks = stage.service.checks(&here, &commit()).await.unwrap();
    assert!(!checks.is_partial);
    let checks = checks.all;
    let states: Vec<_> = checks.iter().map(|check| (check.key.as_str(), check.state, check.can_run_again)).collect();
    // The older pipeline of the same kind was replaced, with the job that failed in it. That one whose jobs are kept back tells its statuses.
    assert_eq!(
        states,
        [
            ("job:7", CheckState::Failed, true),
            ("job:8", CheckState::Skipped, true),
            ("job:9", CheckState::Running, false),
            ("status:5", CheckState::Failed, false),
            ("status:90", CheckState::Passed, false)
        ]
    );
    assert_eq!((checks[0].group.as_deref(), checks[0].seconds, checks[0].summary.as_str()), (Some("test"), Some(192), "script failure"));
    assert_eq!((checks[4].seconds, checks[4].page.as_deref()), (Some(120), Some("https://ci.example/1")));

    stage.on("POST", &format!("{HERE}/jobs/7/retry"), status(201, &job(10, "pending", false))).await;
    stage.service.run_again(&here, &checks[0]).await.unwrap();
    assert_eq!(stage.service.run_again(&here, &check("status:90")).await.unwrap_err().kind, FailureKind::NoPermission);
}

#[tokio::test]
async fn a_commit_that_was_not_pushed_has_no_checks() {
    let stage = stage().await;
    stage.get(&format!("{HERE}/pipelines"), json!([])).await;
    stage.on("GET", &format!("{HERE}/repository/commits/{SHA}/statuses"), status(404, &json!({ "message": "404 Commit Not Found" }))).await;
    assert_eq!(stage.service.checks(&repository(ServiceKind::GitLab), &commit()).await, Ok(Checks::default()));
}

#[tokio::test]
async fn pipelines_beyond_the_fifth_are_told_too() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    // Six kinds, and an older one of the sixth.
    let pipeline = |id: u64, kind: u64| json!({ "id": id, "source": "push", "ref": format!("branch-{kind}") });
    let mut pipelines: Vec<Value> = (1..=6).map(|kind| pipeline(20 - kind, kind)).collect();
    pipelines.push(pipeline(1, 6));
    stage.get(&format!("{HERE}/pipelines"), json!(pipelines)).await;
    for id in 15..=19 {
        stage.get(&format!("{HERE}/pipelines/{id}/jobs"), json!([])).await;
    }
    let told = |id: u64, pipeline: u64, state: &str| json!({ "id": id, "pipeline_id": pipeline, "name": "test", "status": state });
    stage.get(&format!("{HERE}/repository/commits/{SHA}/statuses"), json!([told(100, 14, "success"), told(99, 1, "failed")])).await;
    let checks = stage.service.checks(&here, &commit()).await.unwrap();
    let states: Vec<_> = checks.all.iter().map(|check| (check.key.as_str(), check.state)).collect();
    assert_eq!((states.as_slice(), checks.is_partial), ([("status:100", CheckState::Passed)].as_slice(), false));
    assert_eq!(
        stage.queries(&format!("{HERE}/pipelines/14/jobs")).await,
        [] as [std::vec::Vec<(std::string::String, std::string::String)>; 0]
    );
}

#[tokio::test]
async fn checks_that_are_not_all_there_are_told_as_such() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    let refusal = status(403, &json!({ "message": "403 Forbidden" }));
    stage.on("GET", &format!("{HERE}/pipelines"), refusal.clone()).await;
    let statuses = format!("{HERE}/repository/commits/{SHA}/statuses");
    let told = |id: u64, state: &str| json!({ "id": id, "name": "rspec", "ref": "main", "status": state });
    // Pipelines for members only: the newest of each name counts.
    stage.once("GET", &statuses, ok(&json!([told(1, "failed"), told(2, "success")]))).await;
    let checks = stage.service.checks(&here, &commit()).await.unwrap();
    assert_eq!((checks.all.len(), checks.all[0].state, checks.is_partial), (1, CheckState::Passed, false));
    // Refused, not to be read, and longer than what is read.
    stage.once("GET", &statuses, refusal).await;
    assert!(stage.service.checks(&here, &commit()).await.unwrap().is_partial);
    stage.once("GET", &statuses, ok(&json!([told(1, "success"), { "id": 2 }]))).await;
    assert!(stage.service.checks(&here, &commit()).await.unwrap().is_partial);
    let next = format!("<{}/api/v4{statuses}?page=2>; rel=\"next\"", stage.mock.uri());
    stage.on("GET", &statuses, ok(&json!([told(1, "success")])).insert_header("link", next.as_str())).await;
    assert!(stage.service.checks(&here, &commit()).await.unwrap().is_partial);
}

#[tokio::test]
async fn what_was_said_is_read_back_to_a_time() {
    let stage = stage().await;
    let note = |id: u64, time: &str, system: bool| json!({ "id": id, "body": "Nice", "author": { "id": 1, "username": "samrivera", "name": "Sam" }, "created_at": time, "system": system });
    let merge = format!("{HERE}/merge_requests/1");
    let next = format!("<{}/api/v4{merge}/notes?page=2>; rel=\"next\"", stage.mock.uri());
    let first = json!([note(3, "2026-01-06T00:00:00Z", false), note(2, "2026-01-05T00:00:00Z", true)]);
    stage.once("GET", &format!("{merge}/notes"), ok(&first).insert_header("link", next.as_str())).await;
    let second = json!([note(1, "2026-01-03T00:00:00Z", false), note(0, "2026-01-01T00:00:00Z", false)]);
    stage.once("GET", &format!("{merge}/notes"), ok(&second).insert_header("link", next.as_str())).await;
    let approvals = json!({ "approved_by": [
        { "user": { "username": "root", "name": "Administrator" }, "approved_at": "2026-01-04T04:21:41.050Z" },
        { "user": { "username": "early" }, "approved_at": "2026-01-01T00:00:00Z" },
        { "user": { "username": "ryley" } }
    ] });
    stage.get(&format!("{merge}/approvals"), approvals).await;
    let reviewers = json!([{ "user": { "username": "user1" }, "state": "requested_changes", "created_at": "2022-07-27T17:03:27.684Z" },
        { "user": { "username": "user2" }, "state": "reviewed" }]);
    stage.get(&format!("{merge}/reviewers"), reviewers).await;
    let talk = stage.service.talk(&repository(ServiceKind::GitLab), 1, at(1_767_312_000)).await.unwrap();
    let keys: Vec<_> = talk.comments.iter().map(|comment| comment.key.as_str()).collect();
    assert_eq!(keys, ["note:1", "note:3"]);
    assert_eq!(talk.comments[0].page, "https://gitlab.com/harbour-team/coast/lighthouse/-/merge_requests/1#note_1");
    let reviews: Vec<_> = talk.reviews.iter().map(|review| (review.key.as_str(), review.verdict)).collect();
    // Without a time of their own they are there every time, and none is made up.
    assert_eq!(
        reviews,
        [
            ("approval:ryley", ReviewVerdict::Approved),
            ("changes:user1", ReviewVerdict::ChangesRequested),
            ("approval:root:2026-01-04T04:21:41Z", ReviewVerdict::Approved)
        ]
    );
    let has_time: Vec<_> = talk.reviews.iter().map(|review| review.time.is_some()).collect();
    assert_eq!(has_time, [false, false, true]);
}

#[tokio::test]
async fn protection_and_push_rules_are_told() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    stage
        .get(&format!("{HERE}/repository/branches/release%2F1.0"), json!({ "name": "release/1.0", "protected": true, "can_push": false }))
        .await;
    let level =
        |level: u64| json!([{ "id": 1, "access_level": level, "access_level_description": "x", "user_id": null, "group_id": null }]);
    let protected = json!([
        { "id": 1, "name": "release/*", "push_access_levels": level(40), "merge_access_levels": level(40), "allow_force_push": false },
        { "id": 2, "name": "closed", "push_access_levels": level(0), "merge_access_levels": level(40), "allow_force_push": false }
    ]);
    stage.get(&format!("{HERE}/protected_branches"), protected).await;
    let rule = json!({ "id": 1, "project_id": 3, "commit_message_regex": "Fixes \\d+\\..*", "commit_message_negative_regex": "",
        "branch_name_regex": "", "author_email_regex": null, "max_file_size": 5, "reject_unsigned_commits": true, "member_check": false });
    stage.once("GET", &format!("{HERE}/push_rule"), ok(&rule)).await;
    let rules = stage.service.rules(&here, &branch("release/1.0")).await.unwrap();
    assert!(rules.protected && rules.needs_pull_request && rules.no_force_push && rules.needs_signature && !rules.is_partial);
    assert_eq!(rules.others, ["The commit message must match `Fixes \\d+\\..*`.", "Files can't be larger than 5 MB."]);

    // Branches that aren't there yet; one is waited for by a rule that lets nobody in.
    stage.once("GET", &format!("{HERE}/push_rule"), ok(&Value::Null)).await;
    let rules = stage.service.rules(&here, &branch("closed")).await.unwrap();
    assert!(rules.protected && rules.no_force_push && !rules.needs_signature);
    stage.once("GET", &format!("{HERE}/push_rule"), ok(&json!("null"))).await;
    assert_eq!(stage.service.rules(&here, &branch("new")).await, Ok(Rules::default()));
    // A server without push rules has none; one that keeps them for maintainers has perhaps some.
    let refusal = |code: u16| status(code, &json!({ "message": "no" }));
    stage.once("GET", &format!("{HERE}/push_rule"), refusal(404)).await;
    assert_eq!(stage.service.rules(&here, &branch("new")).await, Ok(Rules::default()));
    let partly = Rules { is_partial: true, ..Rules::default() };
    stage.once("GET", &format!("{HERE}/push_rule"), refusal(403)).await;
    assert_eq!(stage.service.rules(&here, &branch("new")).await, Ok(partly.clone()));
    stage.once("GET", &format!("{HERE}/push_rule"), ok(&json!({ "max_file_size": "large" }))).await;
    assert_eq!(stage.service.rules(&here, &branch("new")).await, Ok(partly.clone()));
    stage.once("GET", &format!("{HERE}/protected_branches"), refusal(403)).await;
    stage.once("GET", &format!("{HERE}/push_rule"), refusal(404)).await;
    assert_eq!(stage.service.rules(&here, &branch("new")).await, Ok(partly));
}

#[tokio::test]
async fn issues_and_people_are_searched() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    let issues = format!("{HERE}/issues");
    stage.get(&issues, json!([{ "iid": 12, "title": "Lamp flickers" }, { "iid": 12, "title": "Lamp flickers" }, { "title": "x" }])).await;
    for words in ["", "lamp", "#12"] {
        let found = stage.service.issues(&here, words).await.unwrap();
        assert_eq!((found.len(), found[0].number), (1, 12), "{words}");
    }
    let queries = stage.queries(&issues).await;
    assert_eq!(queries.len(), 4);
    assert!(has(&queries[1], "search", "lamp") && has(&queries[1], "in", "title") && has(&queries[2], "iids[]", "12"));
    let users = format!("{HERE}/users");
    stage
        .get(&users, json!([{ "id": 1, "username": "samrivera", "name": "Sam Rivera", "avatar_url": "https://gitlab.com/uploads/8.png" }, { "id": 2, "username": "x", "name": null, "avatar_url": "https://secure.gravatar.com/avatar/00" }]))
        .await;
    let people = stage.service.people(&here, "@sam").await.unwrap();
    assert_eq!((people[0].login.as_str(), people[0].name.as_str(), &people[0].email), ("samrivera", "Sam Rivera", &None));
    assert_eq!(people[1].name, "x");
    assert_eq!((people[0].avatar.as_deref(), &people[1].avatar), (Some("https://gitlab.com/uploads/8.png"), &None));
    assert!(has(&stage.queries(&users).await[0], "search", "sam"));
}

#[tokio::test]
async fn pages_are_gitlabs() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    let (main, odd) = (branch("main"), branch("feat/a#b"));
    let page = |place: Place<'_>| stage.service.page(&here, place).unwrap();
    let home = "https://gitlab.com/harbour-team/coast/lighthouse";
    assert_eq!(page(Place::Repository), home);
    assert_eq!(page(Place::Branch(&odd)), format!("{home}/-/tree/feat/a%23b"));
    assert_eq!(page(Place::Commit(&commit())), format!("{home}/-/commit/{SHA}"));
    assert_eq!(page(Place::Comparison { into: &main, from: &odd }), format!("{home}/-/compare/main...feat/a%23b"));
    assert_eq!(page(Place::NewIssue), format!("{home}/-/issues/new"));
    let new =
        NewPullRequest { into: main, from: odd, from_fork: Some(ForkName { owner: "samrivera".to_owned(), name: "my-lamp".to_owned() }) };
    let query = "merge_request%5Bsource_branch%5D=feat%2Fa%23b&merge_request%5Btarget_branch%5D=main";
    let wanted = format!("https://gitlab.com/samrivera/my-lamp/-/merge_requests/new?{query}");
    assert_eq!(stage.service.new_pull_request_page(&here, &new), wanted);
    assert_eq!(stage.service.permissions_page(), "https://gitlab.com/-/user_settings/applications");
    assert_eq!(stage.service.groups_page("an-id"), None);
    assert!(
        !stage.service.capabilities().has(Capability::CheckSteps) && !stage.service.capabilities().has(Capability::InternalRepositories)
    );
}

#[tokio::test]
async fn a_picture_at_a_third_party_is_left_out() {
    let stage = stage().await;
    let here = repository(ServiceKind::GitLab);
    stage.get(&format!("{HERE}/repository/commits/{SHA}"), json!({ "id": SHA, "author_email": "sam+x@site.example" })).await;
    let own = "https://gitlab.com/uploads/-/system/user/avatar/8/avatar.png";
    stage.once("GET", "/avatar", ok(&json!({ "avatar_url": own }))).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await.unwrap().as_deref(), Some(own));
    stage.once("GET", "/avatar", ok(&json!({ "avatar_url": "https://secure.gravatar.com/avatar/00?s=192" }))).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await, Ok(None));
    assert!(has(&stage.queries("/avatar").await[0], "email", "sam+x@site.example"));
}
