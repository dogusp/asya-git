//! Bitbucket Cloud. The samples are from developer.atlassian.com/cloud/bitbucket/rest (2026-12-31), with made-up values; see `common`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use asya_for_git_model::{
    Capability, CheckState, FailureKind, ForkName, NewPullRequest, NewRepository, Owner, OwnerKind, PullRequest, PullRequestState,
    ReviewVerdict, Rules, ServiceKind, Visibility,
};
use asya_for_git_services::{Checks, Place, Source};
use common::{OTHER_SHA, SHA, Stage, address, all_repositories, at, branch, check, commit, has, ok, repository, status};
use serde_json::{Value, json};
use wiremock::{
    Mock,
    matchers::{path, query_param},
};

const HERE: &str = "/repositories/harbour-team/lighthouse";

async fn stage() -> Stage {
    Stage::of(ServiceKind::Bitbucket).await
}

fn page(values: Value) -> Value {
    let mut page = json!({ "pagelen": 100, "page": 1, "size": values.as_array().unwrap().len() });
    page["values"] = values;
    page
}

fn repo(full_name: &str) -> Value {
    json!({
        "type": "repository", "uuid": "{1}", "full_name": full_name, "name": "Lighthouse", "description": "A lamp", "is_private": true,
        "parent": null, "mainbranch": { "type": "branch", "name": "main" }, "enforced_signed_commits": null,
        "links": {
            "html": { "href": format!("https://bitbucket.org/{full_name}") },
            "clone": [{ "name": "https", "href": format!("https://alexmoreau@bitbucket.org/{full_name}.git") },
                { "name": "ssh", "href": format!("git@bitbucket.org:{full_name}.git") }]
        }
    })
}

fn pull(number: u64) -> Value {
    let end = |branch: &str, hash: &str| json!({ "repository": { "full_name": "harbour-team/lighthouse" }, "branch": { "name": branch }, "commit": { "hash": hash } });
    json!({
        "type": "pullrequest", "id": number, "title": "Turn the lamp faster", "summary": { "raw": "It was slow." }, "state": "OPEN",
        "author": { "nickname": "samrivera", "display_name": "Sam Rivera", "uuid": "{8}" }, "draft": false,
        "source": end("faster", &SHA[..12]), "destination": end("main", &OTHER_SHA[..12]),
        "created_on": "2026-01-02T03:04:05.123456+00:00", "updated_on": "2026-01-03T03:04:05+00:00",
        "links": { "html": { "href": format!("https://bitbucket.org/harbour-team/lighthouse/pull-requests/{number}") } }
    })
}

async fn workspaces(stage: &Stage, slugs: &[&str]) {
    let all: Vec<_> =
        slugs.iter().map(|slug| json!({ "administrator": *slug == "pier", "workspace": { "slug": slug, "uuid": "{2}" } })).collect();
    stage.get("/user/workspaces", page(json!(all))).await;
}

#[tokio::test]
async fn repositories_come_workspace_by_workspace() {
    let stage = stage().await;
    workspaces(&stage, &["harbour-team", "locked", "pier"]).await;
    let list =
        |workspace: &str, role: &str| Mock::given(path(format!("/api-host/2.0/repositories/{workspace}"))).and(query_param("role", role));
    let writable = page(json!([{ "full_name": "harbour-team/lighthouse" }]));
    list("harbour-team", "contributor").respond_with(ok(&writable)).expect(1).mount(&stage.mock).await;
    let mut first = page(json!([repo("harbour-team/lighthouse"), { "type": "repository" }]));
    first["next"] = json!(format!("{}/api-host/2.0/repositories/harbour-team?role=member&page=2", stage.mock.uri()));
    list("harbour-team", "member").respond_with(ok(&first)).up_to_n_times(1).mount(&stage.mock).await;
    list("harbour-team", "member").respond_with(ok(&page(json!([repo("harbour-team/buoy")])))).mount(&stage.mock).await;
    let refusal = json!({ "type": "error", "error": { "message": "Two-step verification is required" } });
    stage.on("GET", "/repositories/locked", status(403, &refusal)).await;
    stage.get("/repositories/pier", page(json!([]))).await;
    let (all, pages) = all_repositories(&*stage.service).await.unwrap();
    let keys: Vec<_> = all.iter().map(|it| (it.key.as_str(), it.can_push)).collect();
    assert_eq!((keys.as_slice(), pages), ([("harbour-team/lighthouse", Some(true)), ("harbour-team/buoy", Some(false))].as_slice(), 4));
    assert_eq!(all[0].https, address("https://bitbucket.org/harbour-team/lighthouse.git"));
    assert_eq!(all[0].ssh, Some(address("git@bitbucket.org:harbour-team/lighthouse.git")));
    assert_eq!((all[0].visibility, &all[0].default_branch), (Visibility::Private, &Some(branch("main"))));
    assert_eq!(all[0].is_empty, None);
}

/// The list of those one may push to is refused, which says nothing of a single one.
#[tokio::test]
async fn who_may_push_is_not_known_where_it_is_not_told() {
    let stage = stage().await;
    stage.get(HERE, repo("harbour-team/lighthouse")).await;
    stage.on("GET", "/repositories/harbour-team", status(403, &json!({ "type": "error", "error": { "message": "No" } }))).await;
    let found = stage.service.repository(&address("https://bitbucket.org/harbour-team/lighthouse.git")).await.unwrap();
    assert_eq!(found.can_push, None);
}

#[tokio::test]
async fn nobody_has_to_have_a_workspace() {
    let stage = stage().await;
    workspaces(&stage, &[]).await;
    assert_eq!(all_repositories(&*stage.service).await.unwrap(), (Vec::new(), 1));
    assert_eq!(stage.service.owners().await, Ok(Vec::new()));
    let failure = stage.service.fork(&repository(ServiceKind::Bitbucket), None).await.unwrap_err();
    assert_eq!(failure.kind, FailureKind::NoPermission);
}

#[tokio::test]
async fn the_users_own_workspace_comes_first() {
    let stage = stage().await;
    workspaces(&stage, &["harbour-team", "alexmoreau"]).await;
    let owners = stage.service.owners().await.unwrap();
    let keys: Vec<_> = owners.iter().map(|owner| (owner.key.as_str(), owner.kind)).collect();
    assert_eq!(keys, [("alexmoreau", OwnerKind::User), ("harbour-team", OwnerKind::Group)]);
}

#[tokio::test]
async fn a_repository_is_created_under_its_slug() {
    let stage = stage().await;
    let at = "/repositories/harbour-team/my-lamp";
    stage.once("POST", at, ok(&repo("harbour-team/my-lamp"))).await;
    let taken = json!({ "type": "error", "error": { "message": "Repository with this Slug and Owner already exists." } });
    stage.on("POST", at, status(400, &taken)).await;
    let mut new = NewRepository {
        owner: "harbour-team".to_owned(),
        name: "My Lamp".to_owned(),
        description: "A lamp".to_owned(),
        visibility: Visibility::Public,
    };
    let made = stage.service.create(&new).await.unwrap();
    assert_eq!((made.can_push, made.default_branch, made.is_empty), (Some(true), None, Some(true)));
    assert_eq!(stage.service.create(&new).await.unwrap_err().kind, FailureKind::Exists("My Lamp".to_owned()));
    assert_eq!(stage.bodies(at).await[0], json!({ "scm": "git", "name": "My Lamp", "description": "A lamp", "is_private": false }));
    new.name = "…".to_owned();
    assert!(matches!(stage.service.create(&new).await.unwrap_err().kind, FailureKind::RefusedByRule(_)));
}

#[tokio::test]
async fn a_remote_finds_its_repository() {
    let stage = stage().await;
    stage.get(HERE, repo("harbour-team/lighthouse")).await;
    stage.get("/repositories/harbour-team", page(json!([{ "full_name": "harbour-team/lighthouse" }]))).await;
    for remote in [
        "https://bitbucket.org/harbour-team/lighthouse.git",
        "git@bitbucket.org:harbour-team/lighthouse.git",
        "ssh://git@altssh.bitbucket.org:443/harbour-team/lighthouse.git",
    ] {
        assert_eq!(stage.service.repository(&address(remote)).await.unwrap().can_push, Some(true), "{remote}");
    }
    assert!(has(&stage.queries("/repositories/harbour-team").await[0], "q", "full_name = \"harbour-team/lighthouse\""));
    assert_eq!(stage.service.default_branch(&repository(ServiceKind::Bitbucket)).await, Ok(Some(branch("main"))));

    // It is empty when it has neither branch nor tag, and nobody knows when that isn't told.
    let here = address("https://bitbucket.org/harbour-team/lighthouse.git");
    let refs = format!("{HERE}/refs");
    stage.once("GET", &refs, ok(&page(json!([{ "name": "main" }])))).await;
    stage.once("GET", &refs, ok(&page(json!([])))).await;
    stage.on("GET", &refs, status(403, &json!({}))).await;
    for (is_empty, default) in [(Some(false), Some(branch("main"))), (Some(true), None), (None, Some(branch("main")))] {
        let found = stage.service.repository(&here).await.unwrap();
        assert_eq!((found.is_empty, found.default_branch), (is_empty, default));
    }
}

#[tokio::test]
async fn a_fork_is_waited_for() {
    let stage = stage().await;
    workspaces(&stage, &["harbour-team", "pier"]).await;
    stage.on("POST", &format!("{HERE}/forks"), status(201, &repo("pier/lighthouse"))).await;
    let mut empty = repo("pier/lighthouse");
    empty["mainbranch"] = Value::Null;
    stage.once("GET", "/repositories/pier/lighthouse", status(404, &json!({ "type": "error", "error": { "message": "no" } }))).await;
    stage.once("GET", "/repositories/pier/lighthouse", ok(&empty)).await;
    stage.get("/repositories/pier/lighthouse", repo("pier/lighthouse")).await;
    let here = repository(ServiceKind::Bitbucket);
    let fork = stage.service.fork(&here, None).await.unwrap();
    assert_eq!((fork.key.as_str(), fork.can_push), ("pier/lighthouse", Some(true)));
    let same = Owner { key: "harbour-team".to_owned(), name: "x".to_owned(), kind: OwnerKind::Group, is_public: false };
    stage.service.fork(&here, Some(&same)).await.unwrap();
    let bodies = stage.bodies(&format!("{HERE}/forks")).await;
    assert_eq!(bodies[0], json!({ "workspace": { "slug": "pier" } }));
    assert_eq!(bodies[1], json!({ "workspace": { "slug": "harbour-team" }, "name": "lighthouse-fork" }));
}

#[tokio::test]
async fn pull_requests_get_whole_commits_and_checks() {
    let stage = stage().await;
    let mut fork = pull(2);
    fork["source"]["repository"] = json!({ "full_name": "samrivera/lighthouse" });
    fork["draft"] = json!(true);
    let mut gone = pull(3);
    gone["source"]["repository"] = Value::Null;
    gone["author"] = Value::Null;
    let mut lost = pull(4);
    lost["source"]["commit"] = Value::Null;
    let mut first = page(json!([pull(1), fork, gone, lost]));
    first["next"] = json!(format!("{}/api-host/2.0{HERE}/pullrequests?page=2", stage.mock.uri()));
    stage.once("GET", &format!("{HERE}/pullrequests"), ok(&first)).await;
    stage.get(&format!("{HERE}/pullrequests"), page(json!([pull(1)]))).await;
    let short = &SHA[..12];
    stage.get(&format!("{HERE}/commit/{short}"), json!({ "hash": SHA })).await;
    stage.get(&format!("/repositories/samrivera/lighthouse/commit/{short}"), json!({ "hash": SHA })).await;
    let statuses = page(json!([{ "key": "a", "state": "SUCCESSFUL" }, { "key": "b", "state": "FAILED" }]));
    stage.get(&format!("{HERE}/pullrequests/1/statuses"), statuses).await;
    for number in [2, 3] {
        stage.get(&format!("{HERE}/pullrequests/{number}/statuses"), page(json!([]))).await;
    }
    let here = repository(ServiceKind::Bitbucket);
    let list = stage.service.pull_requests(&here, None, None).await.unwrap();
    let [one, draft, gone] = list.items.as_slice() else { panic!("{:?}", list.items) };
    assert_eq!(list.left_out, 1);
    assert_eq!((one.head.as_str(), one.checks, one.state, one.from_fork), (SHA, Some(CheckState::Failed), PullRequestState::Open, false));
    assert_eq!((one.author.as_str(), one.body.as_str()), ("samrivera", "It was slow."));
    assert_eq!((draft.state, draft.checks, draft.from_fork), (PullRequestState::Draft, None, true));
    assert_eq!((gone.author.as_str(), gone.from_fork, &gone.from_repository), ("Former user", true, &None));
    let source = |of: &PullRequest| stage.service.source(&here, of);
    assert_eq!(source(one), Some(Source::Branch(address("https://bitbucket.org/harbour-team/lighthouse.git"), branch("faster"))));
    assert_eq!(source(draft), Some(Source::Branch(address("https://bitbucket.org/samrivera/lighthouse.git"), branch("faster"))));
    assert_eq!(source(gone), None);
    let odd = branch("a\"b");
    assert_eq!(stage.service.pull_requests(&here, Some(&odd), list.next.as_ref()).await.unwrap().items.len(), 1);
    stage.service.pull_requests(&here, Some(&odd), None).await.unwrap();
    let queries = stage.queries(&format!("{HERE}/pullrequests")).await;
    assert!(has(&queries[2], "q", "state = \"OPEN\" AND source.branch.name = \"a\\\"b\""));
    // The whole name is asked for once, but for the two that asked at the same moment.
    assert!(stage.queries(&format!("{HERE}/commit/{short}")).await.len() <= 2);
}

#[tokio::test]
async fn a_fork_that_is_closed_to_us_costs_no_pull_request() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let from = |number: u64, fork: &str, commit: &str| {
        let mut pull = pull(number);
        pull["source"]["repository"] = json!({ "full_name": fork });
        pull["source"]["commit"]["hash"] = json!(commit);
        pull
    };
    // One in a private fork, one whose fork is gone, and one whose commit is known nowhere.
    let list =
        [from(1, "samrivera/closed", "6dcb09b5b578"), from(2, "samrivera/gone", "a3c4e02c9a37"), from(3, "samrivera/gone", "ffffffffffff")];
    stage.get(&format!("{HERE}/pullrequests"), page(json!(list))).await;
    let nothing = json!({ "type": "error", "error": { "message": "no" } });
    stage.on("GET", "/repositories/samrivera/closed/commit/6dcb09b5b578", status(403, &nothing)).await;
    for hash in ["a3c4e02c9a37", "ffffffffffff"] {
        stage.on("GET", &format!("/repositories/samrivera/gone/commit/{hash}"), status(404, &nothing)).await;
    }
    stage.get(&format!("{HERE}/commit/6dcb09b5b578"), json!({ "hash": SHA })).await;
    stage.get(&format!("{HERE}/commit/a3c4e02c9a37"), json!({ "hash": OTHER_SHA })).await;
    stage.on("GET", &format!("{HERE}/commit/ffffffffffff"), status(404, &nothing)).await;
    let told = stage.service.pull_requests(&here, None, None).await.unwrap();
    let heads: Vec<_> = told.items.iter().map(|pull| (pull.number, pull.head.as_str(), pull.from_fork)).collect();
    assert_eq!((heads.as_slice(), told.left_out), ([(1, SHA, true), (2, OTHER_SHA, true)].as_slice(), 1));
    // Alone it is a failure that says why.
    stage.get(&format!("{HERE}/pullrequests/3"), from(3, "samrivera/gone", "ffffffffffff")).await;
    let failure = stage.service.pull_request(&here, 3).await.unwrap_err();
    assert!(failure.details.contains("newest commit"), "{failure:?}");
}

#[tokio::test]
async fn a_pull_request_is_found_by_its_number() {
    let stage = stage().await;
    let mut merged = pull(9);
    merged["state"] = json!("SUPERSEDED");
    merged["source"]["commit"]["hash"] = json!(SHA);
    stage.get(&format!("{HERE}/pullrequests/9"), merged).await;
    stage.on("GET", &format!("{HERE}/pullrequests/9/statuses"), status(404, &json!({}))).await;
    let found = stage.service.pull_request(&repository(ServiceKind::Bitbucket), 9).await.unwrap();
    assert_eq!((found.state, found.checks), (PullRequestState::Closed, None));
}

#[tokio::test]
async fn pipelines_have_steps_and_are_not_told_twice() {
    let stage = stage().await;
    let pipeline = |number: u64, name: &str| {
        json!({ "type": "pipeline", "uuid": format!("{{{number}}}"), "build_number": number,
            "created_on": "2026-01-02T00:00:00Z", "completed_on": "2026-01-02T00:02:00Z",
            "target": { "type": "pipeline_ref_target", "ref_type": "branch", "ref_name": "main", "commit": { "type": "commit", "hash": SHA } },
            "state": { "name": name, "result": { "name": "FAILED" } } })
    };
    let pipelines = format!("{HERE}/pipelines");
    stage.get(&pipelines, page(json!([pipeline(12, "COMPLETED"), pipeline(11, "COMPLETED")]))).await;
    let steps = json!([
        { "uuid": "{a}", "name": "Build", "state": { "name": "COMPLETED", "result": { "name": "SUCCESSFUL" } },
            "started_on": "2026-01-02T00:00:00Z", "completed_on": "2026-01-02T00:01:00Z" },
        { "uuid": "{b}", "state": { "name": "COMPLETED", "result": { "name": "FAILED" } } }
    ]);
    stage.get(&format!("{pipelines}/%7B12%7D/steps"), page(steps)).await;
    let told =
        |key: &str, url: &str| json!({ "type": "build", "key": key, "name": null, "state": "INPROGRESS", "url": url, "description": null });
    let statuses = json!([
        told("p12", "https://bitbucket.org/harbour-team/lighthouse/pipelines/results/12"),
        told("p11", "https://bitbucket.org/harbour-team/lighthouse/pipelines/results/11"),
        told("other", "https://ci.example/1")
    ]);
    stage.get(&format!("{HERE}/commit/{SHA}/statuses"), page(statuses)).await;
    let here = repository(ServiceKind::Bitbucket);
    let checks = stage.service.checks(&here, &commit()).await.unwrap();
    assert!(!checks.is_partial);
    let checks = checks.all;
    let [first, other] = checks.as_slice() else { panic!("{checks:?}") };
    assert_eq!((first.name.as_str(), first.state, first.seconds, first.can_run_again), ("Pipeline", CheckState::Failed, Some(120), true));
    let steps: Vec<_> = first.steps.iter().map(|step| (step.name.as_str(), step.state, step.seconds)).collect();
    assert_eq!(steps, [("Build", CheckState::Passed, Some(60)), ("Step 2", CheckState::Failed, None)]);
    assert_eq!((other.key.as_str(), other.state, other.can_run_again), ("status:other", CheckState::Running, false));
    assert!(has(&stage.queries(&pipelines).await[0], "target.commit.hash", SHA));

    stage.get(&format!("{pipelines}/%7B12%7D"), pipeline(12, "COMPLETED")).await;
    stage.on("POST", &pipelines, status(201, &pipeline(13, "PENDING"))).await;
    stage.service.run_again(&here, first).await.unwrap();
    let wanted = json!({ "target": { "type": "pipeline_ref_target", "ref_type": "branch", "ref_name": "main", "commit": { "type": "commit", "hash": SHA } } });
    assert_eq!(stage.bodies(&pipelines).await, [wanted]);
    assert_eq!(stage.service.run_again(&here, &check("status:other")).await.unwrap_err().kind, FailureKind::NoPermission);
}

#[tokio::test]
async fn pipelines_beyond_the_fifth_are_told_too() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let pipeline = |number: u64, place: &str| {
        json!({ "uuid": format!("{{{number}}}"), "build_number": number, "target": { "ref_name": place },
            "state": { "name": "COMPLETED", "result": { "name": if number == 1 { "FAILED" } else { "SUCCESSFUL" } } } })
    };
    let all: Vec<Value> = (1..=6).rev().map(|number| pipeline(number, &format!("branch-{number}"))).collect();
    stage.get(&format!("{HERE}/pipelines"), page(json!(all))).await;
    let statuses: Vec<Value> = (1..=6)
        .map(|number| {
            json!({ "key": format!("p{number}"), "state": "SUCCESSFUL",
            "url": format!("https://bitbucket.org/harbour-team/lighthouse/pipelines/results/{number}") })
        })
        .collect();
    stage.get(&format!("{HERE}/commit/{SHA}/statuses"), page(json!(statuses))).await;
    let checks = stage.service.checks(&here, &commit()).await.unwrap();
    let states: Vec<_> = checks.all.iter().map(|check| (check.key.as_str(), check.state)).collect();
    assert_eq!((states.len(), checks.is_partial), (6, false));
    assert_eq!(states[5], ("pipeline:{1}", CheckState::Failed));
    let asked = stage.asked().await;
    assert_eq!(asked.iter().filter(|request| request.url.path().ends_with("/steps")).count(), 5);
}

#[tokio::test]
async fn checks_that_are_not_all_there_are_told_as_such() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let (pipelines, statuses) = (format!("{HERE}/pipelines"), format!("{HERE}/commit/{SHA}/statuses"));
    let nothing = page(json!([]));
    let refusal = status(403, &json!({ "type": "error", "error": { "message": "no" } }));
    let mut long = page(json!([]));
    long["size"] = json!(21);
    let unread = page(json!([{ "key": "a", "state": "SUCCESSFUL" }, { "url": 7 }]));
    for (first, second) in
        [(refusal.clone(), ok(&nothing)), (ok(&long), ok(&nothing)), (ok(&nothing), refusal), (ok(&nothing), ok(&unread))]
    {
        stage.once("GET", &pipelines, first).await;
        stage.once("GET", &statuses, second).await;
        assert!(stage.service.checks(&here, &commit()).await.unwrap().is_partial);
    }
    // Pipelines that are switched off are none.
    stage.once("GET", &pipelines, status(404, &json!({}))).await;
    stage.once("GET", &statuses, ok(&nothing)).await;
    assert_eq!(stage.service.checks(&here, &commit()).await, Ok(Checks::default()));
}

#[tokio::test]
async fn verdicts_and_comments_are_told() {
    let stage = stage().await;
    let mut told = pull(1);
    told["participants"] = json!([
        { "user": { "nickname": "root", "uuid": "{1}" }, "role": "REVIEWER", "approved": true, "state": "approved",
            "participated_on": "2026-01-04T00:37:19.849534+00:00" },
        { "user": { "nickname": "strict", "uuid": "{2}" }, "role": "REVIEWER", "approved": false, "state": "changes_requested",
            "participated_on": "2025-01-01T00:00:00+00:00" },
        { "user": { "nickname": "quiet", "uuid": "{3}" }, "role": "REVIEWER", "approved": false, "state": null, "participated_on": null }
    ]);
    stage.get(&format!("{HERE}/pullrequests/1"), told).await;
    let comment = |id: u64, deleted: bool, pending: bool| {
        json!({ "id": id, "content": { "raw": "Nice" }, "user": { "display_name": "Sam Rivera" }, "deleted": deleted, "pending": pending,
            "created_on": "2026-01-05T00:00:00+00:00", "links": { "html": { "href": "https://evil.example/" } } })
    };
    let comments = format!("{HERE}/pullrequests/1/comments");
    stage.get(&comments, page(json!([comment(1, false, false), comment(2, true, false), comment(3, false, true)]))).await;
    let talk = stage.service.talk(&repository(ServiceKind::Bitbucket), 1, at(1_767_312_000)).await.unwrap();
    let reviews: Vec<_> = talk.reviews.iter().map(|review| (review.key.as_str(), review.verdict)).collect();
    assert_eq!(reviews, [("changes:{2}", ReviewVerdict::ChangesRequested), ("approved:{1}:2026-01-04T00:37:19Z", ReviewVerdict::Approved)]);
    // When changes were asked for isn't told, so no time is made up.
    assert_eq!((talk.reviews[0].time, talk.reviews[1].time.is_some()), (None, true));
    assert_eq!((talk.comments.len(), talk.comments[0].author.as_str()), (1, "Sam Rivera"));
    assert_eq!(talk.comments[0].page, "https://bitbucket.org/harbour-team/lighthouse/pull-requests/1");
    assert!(has(&stage.queries(&comments).await[0], "q", "created_on >= 2026-01-02T00:00:00Z"));
}

#[tokio::test]
async fn restrictions_are_told_to_administrators() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let mut signed = repo("harbour-team/lighthouse");
    signed["enforced_signed_commits"] = json!(true);
    stage.get(HERE, signed).await;
    let refusal = json!({ "type": "error", "error": { "message": "Your credentials lack one or more required privilege scopes." } });
    stage.once("GET", &format!("{HERE}/branch-restrictions"), status(403, &refusal)).await;
    let only_signed = Rules { needs_signature: true, ..Rules::default() };
    // A refusal is not "none".
    assert_eq!(stage.service.rules(&here, &branch("main")).await, Ok(Rules { is_partial: true, ..only_signed.clone() }));
    let glob = |kind: &str, pattern: &str, users: Value, groups: Value| json!({ "kind": kind, "branch_match_kind": "glob", "pattern": pattern, "users": users, "groups": groups });
    let me = json!([{ "uuid": "{00000000-0000-0000-0000-000000000007}" }]);
    let restrictions = json!([
        glob("push", "release/*", json!([]), json!([])),
        glob("push", "mine", me, json!([])),
        glob("push", "team", json!([]), json!([{ "slug": "keepers" }])),
        glob("require_approvals_to_merge", "*", json!([]), json!([])),
        { "kind": "force", "branch_match_kind": "branching_model", "branch_type": "production", "users": [], "groups": [] }
    ]);
    stage.get(&format!("{HERE}/branch-restrictions"), page(restrictions)).await;
    stage.once("GET", &format!("{HERE}/effective-branching-model"), status(403, &refusal)).await;
    assert!(stage.service.rules(&here, &branch("main")).await.unwrap().is_partial);
    stage.get(&format!("{HERE}/effective-branching-model"), json!({ "branch_types": [], "production": { "name": "main" } })).await;
    let rules = stage.service.rules(&here, &branch("release/1.0")).await.unwrap();
    assert!(rules.protected && rules.needs_pull_request && !rules.no_force_push && !rules.is_partial);
    assert_eq!(stage.service.rules(&here, &branch("mine")).await, Ok(only_signed.clone()));
    let team = stage.service.rules(&here, &branch("team")).await.unwrap();
    assert_eq!((team.others.len(), team.is_partial), (1, true));
    assert_eq!(stage.service.rules(&here, &branch("main")).await, Ok(Rules { no_force_push: true, ..only_signed }));
}

#[tokio::test]
async fn people_are_searched_here_and_issues_not_at_all() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let members = json!([{ "user": { "nickname": "samrivera", "display_name": "Sam Rivera",
        "links": { "avatar": { "href": "https://avatar-management--avatars.us-west-2.prod.public.atl-paas.net/x/128" } } } }, { "user": { "nickname": "jo", "display_name": "Jo" } }]);
    stage.get("/workspaces/harbour-team/members", page(members)).await;
    let people = stage.service.people(&here, "@SAM").await.unwrap();
    assert_eq!((people.len(), people[0].login.as_str(), people[0].name.as_str()), (1, "samrivera", "Sam Rivera"));
    assert!(people[0].avatar.is_some());
    assert_eq!(stage.service.people(&here, "").await.unwrap().len(), 2);
    assert_eq!(stage.service.issues(&here, "lamp").await, Ok(Vec::new()));
    assert!(!stage.service.capabilities().has(Capability::Issues));
}

#[tokio::test]
async fn pages_are_bitbuckets() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let (main, odd) = (branch("main"), branch("feat/a#b"));
    let page = |place: Place<'_>| stage.service.page(&here, place);
    let home = "https://bitbucket.org/harbour-team/lighthouse";
    assert_eq!(page(Place::Repository).unwrap(), home);
    assert_eq!(page(Place::Branch(&odd)).unwrap(), format!("{home}/branch/feat/a%23b"));
    assert_eq!(page(Place::Commit(&commit())).unwrap(), format!("{home}/commits/{SHA}"));
    assert_eq!(page(Place::Comparison { into: &main, from: &odd }).unwrap(), format!("{home}/branches/compare/feat/a%23b%0Dmain"));
    assert_eq!(page(Place::NewIssue), None);
    let mut new = NewPullRequest { into: main, from: odd, from_fork: None };
    assert_eq!(stage.service.new_pull_request_page(&here, &new), format!("{home}/pull-requests/new?source=feat%2Fa%23b&dest=main"));
    new.from_fork = Some(ForkName { owner: "samrivera".to_owned(), name: "my-lamp".to_owned() });
    let wanted = "https://bitbucket.org/samrivera/my-lamp/pull-requests/new?source=feat%2Fa%23b&dest=harbour-team%2Flighthouse%3A%3Amain";
    assert_eq!(stage.service.new_pull_request_page(&here, &new), wanted);
    assert_eq!(stage.service.permissions_page(), "https://bitbucket.org/account/settings/app-authorizations/");
    assert_eq!(stage.service.groups_page("an-id"), None);
}

#[tokio::test]
async fn a_picture_comes_from_atlassian() {
    let stage = stage().await;
    let here = repository(ServiceKind::Bitbucket);
    let author = |href: &str| ok(&json!({ "author": { "user": { "links": { "avatar": { "href": href } } } } }));
    let own = "https://avatar-management--avatars.us-west-2.prod.public.atl-paas.net/x/128";
    let at = format!("{HERE}/commit/{SHA}");
    stage.once("GET", &at, author(own)).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await.unwrap().as_deref(), Some(own));
    stage.once("GET", &at, author("https://secure.gravatar.com/avatar/00")).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await, Ok(None));
    stage.once("GET", &at, ok(&json!({}))).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await, Ok(None));
}
