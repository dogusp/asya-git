//! Bitbucket Data Center. The samples are from developer.atlassian.com/server/bitbucket/rest/v819 (2026-12-31), with made-up values; see
//! `common`.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use asya_for_git_auth::Server;
use asya_for_git_model::{
    Capability, CheckState, FailureKind, ForkName, Host, NewPullRequest, NewRepository, Owner, OwnerKind, PullRequest, PullRequestState,
    ReviewVerdict, Rules, ServiceKind, Visibility,
};
use asya_for_git_services::{Checks, Place, Source};
use common::{OTHER_SHA, SHA, Stage, address, all_repositories, at, branch, check, commit, has, ok, repository, status};
use serde_json::{Value, json};
use wiremock::{
    Mock, ResponseTemplate,
    matchers::{path, query_param},
};

const HERE: &str = "/api/latest/projects/PRJ/repos/lighthouse";

async fn stage() -> Stage {
    Stage::of(ServiceKind::BitbucketDataCenter).await
}

fn page(values: Value) -> Value {
    let mut page = json!({ "size": 1, "limit": 25, "isLastPage": true, "start": 0 });
    page["values"] = values;
    page
}

fn repo(project: &str, slug: &str) -> Value {
    let low = project.to_lowercase();
    json!({
        "slug": slug, "id": 1, "name": "Lighthouse", "description": "A lamp", "scmId": "git", "state": "AVAILABLE",
        "statusMessage": "Available", "public": false, "archived": false, "project": { "key": project, "id": 1, "name": "Harbour", "type": "NORMAL" },
        "links": {
            "clone": [{ "href": format!("ssh://git@git.example:7999/{low}/{slug}.git"), "name": "ssh" },
                { "href": format!("https://git.example/scm/{low}/{slug}.git"), "name": "http" }],
            "self": [{ "href": format!("https://git.example/projects/{project}/repos/{slug}/browse") }]
        }
    })
}

fn pull(number: u64) -> Value {
    let end = |branch: &str, commit: &str| json!({ "id": format!("refs/heads/{branch}"), "displayId": branch, "latestCommit": commit, "repository": repo("PRJ", "lighthouse") });
    json!({
        "id": number, "version": 1, "title": "Turn the lamp faster", "description": "It was slow.", "state": "OPEN", "open": true, "closed": false,
        "draft": false, "createdDate": 1_767_323_045_000_u64, "updatedDate": 1_767_409_445_000_u64,
        "fromRef": end("faster", SHA), "toRef": end("main", OTHER_SHA),
        "author": { "user": { "name": "samrivera", "id": 8, "displayName": "Sam Rivera", "slug": "samrivera" }, "role": "AUTHOR" },
        "links": { "self": [{ "href": format!("https://git.example/projects/PRJ/repos/lighthouse/pull-requests/{number}") }] }
    })
}

#[tokio::test]
async fn repositories_come_page_by_page() {
    let stage = stage().await;
    let list = |permission: &str| Mock::given(path("/rest/api/latest/repos")).and(query_param("permission", permission));
    list("REPO_WRITE").respond_with(ok(&page(json!([repo("PRJ", "lighthouse")])))).expect(1).mount(&stage.mock).await;
    let mut first = page(json!([repo("PRJ", "lighthouse"), { "slug": "broken" }]));
    first["isLastPage"] = json!(false);
    first["nextPageStart"] = json!(100);
    list("REPO_READ").respond_with(ok(&first)).up_to_n_times(1).mount(&stage.mock).await;
    let mut other = repo("~sam", "buoy");
    other["links"] = Value::Null;
    other["public"] = json!(true);
    other["defaultBranch"] = json!("trunk");
    other["origin"] = repo("PRJ", "buoy");
    // A public project opens all in it, whatever a repository says of itself.
    let mut open = repo("OPEN", "pier");
    open["project"]["public"] = json!(true);
    list("REPO_READ").respond_with(ok(&page(json!([other, open])))).mount(&stage.mock).await;
    let (all, pages) = all_repositories(&*stage.service).await.unwrap();
    assert_eq!((all.len(), pages), (3, 2));
    assert_eq!((all[0].key.as_str(), all[0].can_push, all[0].visibility), ("PRJ/lighthouse", Some(true), Visibility::Private));
    assert_eq!(all[0].ssh, Some(address("ssh://git@git.example:7999/prj/lighthouse.git")));
    assert_eq!((all[1].key.as_str(), all[1].can_push, all[1].visibility), ("~sam/buoy", Some(false), Visibility::Public));
    assert_eq!(all[1].https, address("https://git.example/scm/~sam/buoy.git"));
    assert_eq!((all[1].parent.as_deref(), &all[1].default_branch), (Some("PRJ/buoy"), &Some(branch("trunk"))));
    assert_eq!(all[1].page, "https://git.example/projects/~sam/repos/buoy");
    assert_eq!((all[2].key.as_str(), all[2].visibility, all[2].is_empty), ("OPEN/pier", Visibility::Public, None));
    assert!(stage.queries("/api/latest/repos").await.iter().any(|query| has(query, "start", "100")));
}

#[tokio::test]
async fn a_list_that_goes_round_has_an_end() {
    let stage = stage().await;
    let round = json!({ "values": [], "isLastPage": false, "nextPageStart": 0 });
    stage.get("/api/latest/repos", round).await;
    assert_eq!(all_repositories(&*stage.service).await.unwrap(), (Vec::new(), 1));
}

#[tokio::test]
async fn owners_are_the_user_and_the_projects_they_lead() {
    let stage = stage().await;
    // The place of a user is named after the slug, which is not always the name. The filter finds others too.
    let users =
        json!([{ "name": "alexmoreau-2", "id": 9, "slug": "alexmoreau-2" }, { "name": "alexmoreau", "id": 7, "slug": "alex_moreau" }]);
    stage.once("GET", "/api/latest/users", ok(&page(users))).await;
    stage.on("GET", "/api/latest/users", status(404, &json!({}))).await;
    let projects = json!([{ "key": "PRJ", "id": 1, "name": "Harbour", "public": true }, { "key": "~ALEXMOREAU", "name": "Alex" }]);
    stage.get("/api/latest/projects", page(projects)).await;
    let owners = stage.service.owners().await.unwrap();
    let keys: Vec<_> = owners.iter().map(|owner| (owner.key.as_str(), owner.name.as_str(), owner.kind, owner.is_public)).collect();
    assert_eq!(keys, [("~alex_moreau", "Alex Moreau", OwnerKind::User, false), ("PRJ", "Harbour", OwnerKind::Group, true)]);
    assert!(has(&stage.queries("/api/latest/users").await[0], "filter", "alexmoreau"));
    // A place that isn't told is not guessed.
    assert!(stage.service.owners().await.unwrap().iter().all(|owner| owner.kind == OwnerKind::Group));
}

#[tokio::test]
async fn a_repository_is_created() {
    let stage = stage().await;
    let at = "/api/latest/projects/PRJ/repos";
    stage.once("POST", at, status(201, &repo("PRJ", "lighthouse"))).await;
    let taken = json!({ "errors": [{ "context": "name", "message": "This repository URL is already taken.", "exceptionName": null }] });
    stage.on("POST", at, status(409, &taken)).await;
    let new = NewRepository {
        owner: "PRJ".to_owned(),
        name: "Lighthouse".to_owned(),
        description: "A lamp".to_owned(),
        visibility: Visibility::Public,
    };
    let made = stage.service.create(&new).await.unwrap();
    assert_eq!((made.can_push, made.is_empty), (Some(true), Some(true)));
    assert_eq!(stage.service.create(&new).await.unwrap_err().kind, FailureKind::Exists("Lighthouse".to_owned()));
    assert_eq!(stage.bodies(at).await[0], json!({ "name": "Lighthouse", "scmId": "git", "description": "A lamp", "public": true }));
}

#[tokio::test]
async fn a_remote_finds_its_repository() {
    let stage = stage().await;
    for project in ["prj", "PRJ"] {
        stage.get(&format!("/api/latest/projects/{project}/repos/lighthouse"), repo("PRJ", "lighthouse")).await;
    }
    stage.get("/api/latest/repos", page(json!([repo("PRJ", "lighthouse")]))).await;
    let default = format!("{HERE}/branches/default");
    stage.once("GET", &default, ok(&json!({ "id": "refs/heads/main", "displayId": "main", "type": "BRANCH" }))).await;
    // Without commits.
    stage.on("GET", &default, ResponseTemplate::new(204)).await;
    let found = stage.service.repository(&address("https://git.example/scm/prj/lighthouse.git")).await.unwrap();
    assert_eq!((found.key.as_str(), found.can_push, found.default_branch), ("PRJ/lighthouse", Some(true), Some(branch("main"))));
    assert_eq!(found.is_empty, Some(false));
    let found = stage.service.repository(&address("ssh://git@git.example:7999/prj/lighthouse.git")).await.unwrap();
    assert_eq!((found.key.as_str(), found.default_branch, found.is_empty), ("PRJ/lighthouse", None, Some(true)));
    assert!(has(&stage.queries("/api/latest/repos").await[0], "projectkey", "PRJ"));
}

#[tokio::test]
async fn a_server_in_a_folder_is_found_too() {
    let server = Server::own(ServiceKind::BitbucketDataCenter, Host::parse("git.example/bitbucket").unwrap()).unwrap();
    let stage = Stage::at(server).await;
    stage.get("/api/latest/projects/prj/repos/lighthouse", repo("PRJ", "lighthouse")).await;
    stage.get("/api/latest/repos", page(json!([]))).await;
    let found = stage.service.repository(&address("https://git.example/bitbucket/scm/prj/lighthouse.git")).await.unwrap();
    // The address in the answer is not one of this server's.
    assert_eq!(found.https, address("https://git.example/bitbucket/scm/prj/lighthouse.git"));
    assert!(!stage.service.knows(&address("https://git.example/other/scm/prj/lighthouse.git")));
}

#[tokio::test]
async fn a_fork_is_waited_for() {
    let stage = stage().await;
    let state = |state: &str| {
        let mut fork = repo("~alexmoreau", "lighthouse");
        fork["state"] = json!(state);
        fork["statusMessage"] = json!("The disk is full");
        fork
    };
    stage.on("POST", HERE, status(201, &state("INITIALISING"))).await;
    let fork = "/api/latest/projects/~alexmoreau/repos/lighthouse";
    stage.once("GET", fork, ok(&state("INITIALISING"))).await;
    stage.once("GET", fork, ok(&state("AVAILABLE"))).await;
    stage.get(fork, state("INITIALISATION_FAILED")).await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let made = stage.service.fork(&here, None).await.unwrap();
    assert_eq!((made.key.as_str(), made.can_push, made.default_branch), ("~alexmoreau/lighthouse", Some(true), Some(branch("main"))));
    let to = Owner { key: "PIER".to_owned(), name: "Pier".to_owned(), kind: OwnerKind::Group, is_public: false };
    assert_eq!(stage.service.fork(&here, Some(&to)).await.unwrap_err().details, "The disk is full");
    assert_eq!(stage.bodies(HERE).await, [json!({}), json!({ "project": { "key": "PIER" } })]);
}

#[tokio::test]
async fn pull_requests_ask_once_for_all_checks() {
    let stage = stage().await;
    let mut fork = pull(2);
    fork["fromRef"]["repository"] = repo("~sam", "lighthouse");
    fork["draft"] = json!(true);
    fork["fromRef"]["latestCommit"] = json!(OTHER_SHA);
    let mut gone = pull(3);
    gone["fromRef"]["repository"] = Value::Null;
    gone["fromRef"]["id"] = json!("refs/heads/slower");
    gone["author"] = Value::Null;
    let mut list = page(json!([pull(1), fork, gone, { "id": 4 }]));
    list["isLastPage"] = json!(false);
    list["nextPageStart"] = json!(100);
    stage.get(&format!("{HERE}/pull-requests"), list).await;
    let stats = json!({ SHA: { "successful": 3, "inProgress": 0, "failed": 1, "cancelled": 0, "unknown": 0 } });
    stage.on("POST", "/build-status/latest/commits/stats", ok(&stats)).await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let page = stage.service.pull_requests(&here, None, None).await.unwrap();
    let [one, draft, gone] = page.items.as_slice() else { panic!("{:?}", page.items) };
    assert_eq!(page.left_out, 1);
    assert_eq!(
        (one.checks, one.state, one.from_fork, one.opened),
        (Some(CheckState::Failed), PullRequestState::Open, false, at(1_767_323_045))
    );
    assert_eq!((draft.checks, draft.state, draft.from_fork), (None, PullRequestState::Draft, true));
    assert_eq!((gone.author.as_str(), gone.from_fork, &gone.from_repository), ("Former user", true, &None));
    let source = |of: &PullRequest| stage.service.source(&here, of);
    assert_eq!(source(one), Some(Source::Branch(address("https://git.example/scm/prj/lighthouse.git"), branch("faster"))));
    assert_eq!(source(draft), Some(Source::Branch(address("https://git.example/scm/~sam/lighthouse.git"), branch("faster"))));
    assert_eq!(source(gone), None);
    assert_eq!(stage.bodies("/build-status/latest/commits/stats").await, [json!([SHA, OTHER_SHA, SHA])]);
    let slower = branch("slower");
    let some = stage.service.pull_requests(&here, Some(&slower), page.next.as_ref()).await.unwrap();
    assert_eq!((some.items.len(), some.items[0].number), (1, 3));
    assert!(has(&stage.queries(&format!("{HERE}/pull-requests")).await[1], "start", "100"));
}

#[tokio::test]
async fn a_pull_request_is_found_by_its_number() {
    let stage = stage().await;
    let mut declined = pull(9);
    declined["state"] = json!("DECLINED");
    stage.get(&format!("{HERE}/pull-requests/9"), declined).await;
    stage.on("POST", "/build-status/latest/commits/stats", ok(&json!({}))).await;
    let found = stage.service.pull_request(&repository(ServiceKind::BitbucketDataCenter), 9).await.unwrap();
    assert_eq!((found.state, found.checks), (PullRequestState::Closed, None));
}

#[tokio::test]
async fn builds_are_checks_that_run_elsewhere() {
    let stage = stage().await;
    let build = json!({ "key": "TEST-REP3", "name": "Database Matrix Tests", "state": "FAILED", "parent": "TEST-REP", "duration": 61_500,
        "description": "A description of the build goes here", "url": "https://bamboo.example.com/browse/TEST-REP3" });
    stage.get(&format!("/build-status/latest/commits/{SHA}"), page(json!([build, { "key": "x", "state": "SOMETHING_NEW" }]))).await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let checks = stage.service.checks(&here, &commit()).await.unwrap();
    assert!(!checks.is_partial);
    let checks = checks.all;
    assert_eq!((checks[0].state, checks[0].seconds, checks[0].group.as_deref()), (CheckState::Failed, Some(61), Some("TEST-REP")));
    assert_eq!((checks[1].name.as_str(), checks[1].state, checks[1].can_run_again), ("x", CheckState::Skipped, false));
    assert_eq!(stage.service.run_again(&here, &check("x")).await.unwrap_err().kind, FailureKind::NoPermission);
    let capabilities = stage.service.capabilities();
    assert!(
        !capabilities.has(Capability::RunChecksAgain) && !capabilities.has(Capability::CheckSteps) && !capabilities.has(Capability::Issues)
    );
}

#[tokio::test]
async fn builds_that_are_not_all_there_are_told_as_such() {
    let stage = stage().await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let at = format!("/build-status/latest/commits/{SHA}");
    let refusal = status(401, &json!({ "errors": [{ "message": "no" }] })).insert_header("x-ausername", "alexmoreau");
    stage.once("GET", &at, refusal).await;
    assert_eq!(stage.service.checks(&here, &commit()).await, Ok(Checks { all: Vec::new(), is_partial: true }));
    stage.once("GET", &at, ok(&page(json!([{ "key": "x", "state": "SUCCESSFUL" }, null])))).await;
    let some = stage.service.checks(&here, &commit()).await.unwrap();
    assert_eq!((some.all.len(), some.is_partial), (1, true));
    // More than are read: every page says that another follows.
    for start in 1..=5 {
        let mut long = page(json!([{ "key": "x", "state": "SUCCESSFUL" }]));
        long["isLastPage"] = json!(false);
        long["nextPageStart"] = json!(start);
        stage.once("GET", &at, ok(&long)).await;
    }
    let endless = stage.service.checks(&here, &commit()).await.unwrap();
    assert_eq!((endless.all.len(), endless.is_partial), (5, true));
}

#[tokio::test]
async fn verdicts_and_answers_are_told() {
    let stage = stage().await;
    let user = json!({ "name": "samrivera", "id": 8, "displayName": "Sam Rivera" });
    // Milliseconds: the 5th of January 2026 and later.
    let comment = |id: u64, inner: Value| json!({ "id": id, "text": "Nice", "author": user, "createdDate": 1_767_571_200_000_u64 + id * 1000, "comments": inner, "severity": "NORMAL" });
    let activity = |id: u64, action: &str, comment: Value| json!({ "id": id, "createdDate": 1_767_571_200_000_u64 + id * 1000, "user": user, "action": action, "comment": comment });
    let activities = json!([
        activity(5, "SOMETHING_NEW", Value::Null),
        activity(4, "REVIEWED", Value::Null),
        activity(3, "APPROVED", Value::Null),
        activity(2, "COMMENTED", comment(1, json!([comment(2, json!([]))]))),
        { "id": 1, "action": "APPROVED", "createdDate": 0, "user": user }
    ]);
    stage.get(&format!("{HERE}/pull-requests/1/activities"), page(activities)).await;
    let talk = stage.service.talk(&repository(ServiceKind::BitbucketDataCenter), 1, at(1_767_312_000)).await.unwrap();
    let keys: Vec<_> = talk.comments.iter().map(|comment| comment.key.as_str()).collect();
    assert_eq!(keys, ["comment:1", "comment:2"]);
    let reviews: Vec<_> = talk.reviews.iter().map(|review| (review.key.as_str(), review.verdict)).collect();
    assert_eq!(reviews, [("activity:3", ReviewVerdict::Approved), ("activity:4", ReviewVerdict::ChangesRequested)]);
}

#[tokio::test]
async fn branch_permissions_are_told_to_administrators() {
    let stage = stage().await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let at = "/branch-permissions/latest/projects/PRJ/repos/lighthouse/restrictions";
    let refusal = json!({ "errors": [{ "context": null, "message": "You are not permitted to access this resource",
        "exceptionName": "com.atlassian.bitbucket.AuthorisationException" }] });
    // Data Center says 401 to somebody it knows.
    stage.once("GET", at, status(401, &refusal).insert_header("x-ausername", "alexmoreau")).await;
    assert_eq!(stage.service.rules(&here, &branch("main")).await, Ok(Rules { is_partial: true, ..Rules::default() }));
    let rule = |kind: &str, matcher: &str, id: &str, users: Value, groups: Value| {
        json!({ "id": 1, "type": kind, "matcher": { "id": id, "displayId": id, "type": { "id": matcher, "name": "x" }, "active": true },
            "users": users, "groups": groups, "accessKeys": [] })
    };
    let restrictions = json!([
        rule("pull-request-only", "BRANCH", "refs/heads/main", json!([]), json!([])),
        rule("fast-forward-only", "PATTERN", "release/*", json!([]), json!([])),
        rule("read-only", "BRANCH", "refs/heads/mine", json!([{ "name": "alexmoreau", "id": 7 }]), json!([])),
        rule("read-only", "BRANCH", "refs/heads/team", json!([]), json!(["keepers"]))
    ]);
    // Which branches that one is for, nobody here knows.
    let new = json!([rule("read-only", "SOMETHING_NEW", "x", json!([]), json!([]))]);
    stage.once("GET", at, ok(&page(new))).await;
    assert_eq!(stage.service.rules(&here, &branch("main")).await, Ok(Rules { is_partial: true, ..Rules::default() }));
    stage.get(at, page(restrictions)).await;
    let rules = stage.service.rules(&here, &branch("main")).await.unwrap();
    assert!(rules.protected && rules.needs_pull_request && !rules.no_force_push && !rules.is_partial);
    assert_eq!(stage.service.rules(&here, &branch("release/1.0")).await, Ok(Rules { no_force_push: true, ..Rules::default() }));
    assert_eq!(stage.service.rules(&here, &branch("mine")).await, Ok(Rules::default()));
    let team = stage.service.rules(&here, &branch("team")).await.unwrap();
    assert_eq!((team.others.as_slice(), team.is_partial), (["Only some groups can push to this branch.".to_owned()].as_slice(), true));
}

#[tokio::test]
async fn people_are_those_who_can_read_it() {
    let stage = stage().await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let users =
        json!([{ "name": "jcitizen", "id": 101, "displayName": "Jane Citizen", "emailAddress": "jane@example.com" }, { "name": "bot" }]);
    stage.get("/api/latest/users", page(users)).await;
    let people = stage.service.people(&here, "@jane").await.unwrap();
    assert_eq!((people[0].name.as_str(), people[0].email.as_deref()), ("Jane Citizen", Some("jane@example.com")));
    assert_eq!((people[1].name.as_str(), &people[1].email), ("bot", &None));
    let query = &stage.queries("/api/latest/users").await[0];
    assert!(
        has(query, "filter", "jane") && has(query, "permission.projectKey", "PRJ") && has(query, "permission.repositorySlug", "lighthouse")
    );
    assert_eq!(stage.service.issues(&here, "lamp").await, Ok(Vec::new()));
}

#[tokio::test]
async fn pages_are_those_of_the_server() {
    let stage = stage().await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let (main, odd) = (branch("main"), branch("feat/a#b"));
    let page = |place: Place<'_>| stage.service.page(&here, place);
    let home = "https://git.example/projects/PRJ/repos/lighthouse";
    let name = "refs%2Fheads%2Ffeat%2Fa%23b";
    assert_eq!(page(Place::Repository).unwrap(), format!("{home}/browse"));
    assert_eq!(page(Place::Branch(&odd)).unwrap(), format!("{home}/browse?at={name}"));
    assert_eq!(page(Place::Commit(&commit())).unwrap(), format!("{home}/commits/{SHA}"));
    let comparison = format!("{home}/compare/commits?sourceBranch={name}&targetBranch=refs%2Fheads%2Fmain");
    assert_eq!(page(Place::Comparison { into: &main, from: &odd }).unwrap(), comparison);
    assert_eq!(page(Place::NewIssue), None);
    let new = NewPullRequest { into: main, from: odd, from_fork: Some(ForkName { owner: "~sam".to_owned(), name: "my-lamp".to_owned() }) };
    let query = format!("create&sourceBranch={name}&targetBranch=refs%2Fheads%2Fmain");
    let wanted = format!("https://git.example/projects/~sam/repos/my-lamp/pull-requests?{query}");
    assert_eq!(stage.service.new_pull_request_page(&here, &new), wanted);
    assert!(stage.service.permissions_page().starts_with("https://git.example/"));
}

#[tokio::test]
async fn a_picture_comes_from_the_server() {
    let stage = stage().await;
    let here = repository(ServiceKind::BitbucketDataCenter);
    let commits = format!("{HERE}/commits");
    let author = |url: &str| ok(&page(json!([{ "id": SHA, "author": { "name": "sam", "avatarUrl": url } }])));
    stage.once("GET", &commits, author("/users/sam/avatar.png?s=96")).await;
    let own = "https://git.example/users/sam/avatar.png?s=96";
    assert_eq!(stage.service.author_picture(&here, &commit()).await.unwrap().as_deref(), Some(own));
    stage.once("GET", &commits, author("https://secure.gravatar.com/avatar/00")).await;
    assert_eq!(stage.service.author_picture(&here, &commit()).await, Ok(None));
}
