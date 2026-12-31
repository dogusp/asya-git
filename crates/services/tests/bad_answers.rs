//! Every call of every service with every kind of bad answer: none falls, and each says what it means.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::time::{Duration, Instant};

use asya_for_git_model::{BranchName, Failure, FailureKind, NewRepository, RemoteRepository, ServiceKind, Visibility};
use asya_for_git_services::Service;
use common::{Stage, all_repositories, at, branch, check, commit, ok, repository, server, signed_in, status};
use futures_util::future::BoxFuture;
use serde_json::json;
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::TcpListener,
};
use wiremock::ResponseTemplate;

const ALL: [ServiceKind; 4] = [ServiceKind::GitHub, ServiceKind::GitLab, ServiceKind::Bitbucket, ServiceKind::BitbucketDataCenter];

type Call<'a> = (&'static str, BoxFuture<'a, Result<(), Failure>>);

/// Whatever the calls need.
struct Given {
    here: RemoteRepository,
    main: BranchName,
    new: NewRepository,
    commit: asya_for_git_model::ObjectId,
    check: asya_for_git_model::Check,
}

impl Given {
    fn of(kind: ServiceKind) -> Self {
        let (owner, key) = match kind {
            ServiceKind::GitHub => ("alexmoreau", "job:7"),
            ServiceKind::GitLab => ("user", "job:7"),
            ServiceKind::Bitbucket => ("harbour-team", "pipeline:{7}"),
            ServiceKind::BitbucketDataCenter => ("PRJ", "x"),
        };
        let new = NewRepository {
            owner: owner.to_owned(),
            name: "lighthouse".to_owned(),
            description: String::new(),
            visibility: Visibility::Private,
        };
        Self { here: repository(kind), main: branch("main"), new, commit: commit(), check: check(key) }
    }

    fn calls<'a>(&'a self, service: &'a dyn Service) -> Vec<Call<'a>> {
        macro_rules! call {
            ($name:literal, $call:expr) => {
                ($name, Box::pin(async move { $call.await.map(|_| ()) }) as BoxFuture<'a, _>)
            };
        }
        let here = &self.here;
        vec![
            call!("repositories", service.repositories(None)),
            call!("owners", service.owners()),
            call!("create", service.create(&self.new)),
            call!("repository", service.repository(&here.https)),
            call!("fork", service.fork(here, None)),
            call!("default_branch", service.default_branch(here)),
            call!("pull_requests", service.pull_requests(here, None, None)),
            call!("pull_requests of a branch", service.pull_requests(here, Some(&self.main), None)),
            call!("pull_request", service.pull_request(here, 1)),
            call!("checks", service.checks(here, &self.commit)),
            call!("run_again", service.run_again(here, &self.check)),
            call!("talk", service.talk(here, 1, at(0))),
            call!("rules", service.rules(here, &self.main)),
            call!("issues", service.issues(here, "lamp")),
            call!("people", service.people(here, "sam")),
            call!("author_picture", service.author_picture(here, &self.commit)),
        ]
    }
}

/// Whether a call asks the service at all.
fn asks(kind: ServiceKind, call: &str) -> bool {
    match kind {
        ServiceKind::Bitbucket => call != "issues",
        ServiceKind::BitbucketDataCenter => call != "issues" && call != "run_again",
        _ => true,
    }
}

/// Gives every call this answer and looks at what comes of it.
async fn each(answer: impl Fn() -> ResponseTemplate, is_right: impl Fn(&Result<(), Failure>) -> bool) {
    for kind in ALL {
        let given = Given::of(kind);
        let stage = Stage::of(kind).await;
        stage.always(answer()).await;
        for (name, call) in given.calls(&*stage.service) {
            let result = call.await;
            assert!(!asks(kind, name) || is_right(&result), "{kind:?}, {name}: {result:?}");
        }
    }
}

fn is(result: &Result<(), Failure>, wanted: &FailureKind) -> bool {
    result.as_ref().is_err_and(|failure| failure.kind == *wanted)
}

#[tokio::test]
async fn a_dead_sign_in_is_told() {
    let answer = || status(401, &json!({ "message": "Bad credentials", "documentation_url": "https://docs.github.com/rest" }));
    each(answer, |result| result.as_ref().is_err_and(|failure| matches!(failure.kind, FailureKind::SignIn(_)))).await;
}

#[tokio::test]
async fn no_permission_is_told_or_borne() {
    each(|| status(403, &json!({ "message": "Forbidden" })), |result| result.is_ok() || is(result, &FailureKind::NoPermission)).await;
}

#[tokio::test]
async fn what_is_missing_is_told_or_borne() {
    // A fork that isn't there yet is waited for, but the call that makes it is refused first.
    each(|| status(404, &json!({ "message": "Not Found" })), |result| result.is_ok() || is(result, &FailureKind::NotFound)).await;
    each(|| status(410, &json!({ "message": "Gone" })), |result| result.is_ok() || is(result, &FailureKind::NotFound)).await;
}

#[tokio::test]
async fn a_limit_is_told_with_its_time() {
    let answer = || status(429, &json!({ "message": "Too many" })).insert_header("retry-after", "3600");
    each(answer, |result| result.as_ref().is_err_and(|failure| matches!(failure.kind, FailureKind::Wait(3500..=3600)))).await;
}

#[tokio::test]
async fn trouble_at_the_service_is_told() {
    for code in [500, 502, 503, 504] {
        each(
            move || ResponseTemplate::new(code).set_body_string("<html>Oh</html>"),
            |result| is(result, &FailureKind::ServiceTrouble(code)),
        )
        .await;
    }
}

#[tokio::test]
async fn an_answer_that_is_cut_off_is_told() {
    let answer = || ResponseTemplate::new(200).set_body_raw("{\"values\":[{\"id\":", "application/json");
    each(answer, |result| result.is_ok() || is(result, &FailureKind::Unknown)).await;
}

#[tokio::test]
async fn a_page_of_a_proxy_is_no_answer() {
    // Running again reads no answer.
    let answer = || ResponseTemplate::new(200).set_body_raw("<html>Sign in to the network</html>", "text/html");
    each(answer, |result| result.is_ok() || is(result, &FailureKind::Unknown)).await;
    for kind in ALL {
        let stage = Stage::of(kind).await;
        stage.always(answer()).await;
        assert_eq!(all_repositories(&*stage.service).await.unwrap_err().kind, FailureKind::Unknown, "{kind:?}");
    }
}

#[tokio::test]
async fn nothing_strange_makes_a_call_fall() {
    for answer in [
        json!({}),
        json!([]),
        json!(null),
        json!("text"),
        json!({ "data": null }),
        json!({ "data": { "repository": {}, "project": {}, "viewer": {} } }),
        json!({ "values": null, "isLastPage": "maybe" }),
        json!({ "values": [null, 1, "a", [], {}] }),
        json!([null, 1, "a", [], {}]),
    ] {
        each(|| ok(&answer), |_| true).await;
    }
}

#[tokio::test]
async fn an_answer_without_end_is_not_read() {
    for kind in ALL {
        let stage = Stage::of(kind).await;
        let huge = vec![b' '; 17 * 1024 * 1024];
        stage.always(ResponseTemplate::new(200).set_body_raw(huge, "application/json")).await;
        assert_eq!(all_repositories(&*stage.service).await.unwrap_err().kind, FailureKind::Unknown, "{kind:?}");
    }
}

/// Answers every connection with these bytes and closes it.
async fn raw(answer: Vec<u8>) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        while let Ok((mut stream, _)) = listener.accept().await {
            let answer = answer.clone();
            tokio::spawn(async move {
                let mut request = [0; 8192];
                let _ = stream.read(&mut request).await;
                let _ = stream.write_all(&answer).await;
                let _ = stream.shutdown().await;
            });
        }
    });
    address
}

#[tokio::test]
async fn a_connection_that_breaks_is_told() {
    let broken = raw(b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: 1000\r\n\r\n[{\"id\":".to_vec()).await;
    // Bound and let go: nobody listens there.
    let nobody = format!("http://{}", TcpListener::bind("127.0.0.1:0").await.unwrap().local_addr().unwrap());
    for address in [broken, nobody] {
        for kind in ALL {
            let service = signed_in(server(kind), &address, None).await;
            assert_eq!(all_repositories(&*service).await.unwrap_err().kind, FailureKind::Offline, "{kind:?} {address}");
        }
    }
}

#[tokio::test]
async fn an_answer_that_never_says_its_length_has_an_end() {
    // Chunks of 1 MB, more than are read.
    let mut answer = b"HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ntransfer-encoding: chunked\r\n\r\n".to_vec();
    for _ in 0..18 {
        answer.extend(b"100000\r\n");
        answer.extend(vec![b' '; 1024 * 1024]);
        answer.extend(b"\r\n");
    }
    answer.extend(b"0\r\n\r\n");
    let service = signed_in(server(ServiceKind::GitHub), &raw(answer).await, None).await;
    let failure = all_repositories(&*service).await.unwrap_err();
    assert_eq!((failure.kind, failure.details.as_str()), (FailureKind::Unknown, "The service's answer is far too long."));
}

#[tokio::test]
async fn trouble_that_passes_is_not_told() {
    for kind in ALL {
        let stage = Stage::of(kind).await;
        let given = Given::of(kind);
        // Once each for the first two tries.
        for code in [502, 503] {
            let trouble = wiremock::Mock::given(wiremock::matchers::any()).respond_with(ResponseTemplate::new(code));
            trouble.up_to_n_times(1).with_priority(1).mount(&stage.mock).await;
        }
        stage.always(status(404, &json!({ "message": "Not Found" }))).await;
        let failure = stage.service.default_branch(&given.here).await;
        assert!(failure.is_ok() || failure.is_err_and(|failure| failure.kind == FailureKind::NotFound), "{kind:?}");
        assert_eq!(stage.asked().await.len(), 3, "{kind:?}");
        // What changes something is never sent twice.
        let changing = Stage::of(kind).await;
        changing.always(ResponseTemplate::new(502)).await;
        assert_eq!(changing.service.create(&given.new).await.unwrap_err().kind, FailureKind::ServiceTrouble(502));
        assert_eq!(changing.asked().await.len(), 1, "{kind:?}");
    }
}

#[tokio::test]
async fn a_short_wait_is_waited_out() {
    let stage = Stage::of(ServiceKind::GitLab).await;
    stage.once("GET", "/projects", status(429, &json!({ "message": "Retry later" })).insert_header("retry-after", "2")).await;
    stage.get("/projects", json!([])).await;
    let start = Instant::now();
    assert!(all_repositories(&*stage.service).await.is_ok());
    assert!(start.elapsed() >= common::SECOND * 2);
}

#[tokio::test]
async fn a_quiet_service_is_not_asked() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    // docs.github.com/en/rest/using-the-rest-api/rate-limits-for-the-rest-api: 403 with nothing left, until a moment.
    let reset = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_secs() + 1800;
    let refusal = status(403, &json!({ "message": "API rate limit exceeded for user ID 7." }));
    let refusal = refusal.insert_header("x-ratelimit-remaining", "0").insert_header("x-ratelimit-reset", reset.to_string().as_str());
    stage.once("GET", "/user/repos", refusal).await;
    stage.always(ok(&json!({ "data": { "viewer": { "organizations": { "nodes": [] } } } }))).await;
    for _ in 0..2 {
        let failure = all_repositories(&*stage.service).await.unwrap_err();
        assert!(matches!(failure.kind, FailureKind::Wait(1700..=1800)), "{failure:?}");
    }
    assert_eq!(stage.asked().await.len(), 1);
    assert!(stage.service.rest().unwrap() > Duration::from_mins(28));
    // GraphQL is counted apart.
    assert_eq!(stage.service.owners().await.unwrap().len(), 1);
}

#[tokio::test]
async fn who_waits_for_a_turn_hears_of_the_limit() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    let refusal = status(429, &json!({ "message": "Too many" })).insert_header("retry-after", "3600");
    stage.once("GET", "/user/repos", refusal).await;
    // The others that were sent with it are still on their way when it comes.
    stage.always(ok(&json!([])).set_delay(Duration::from_millis(300))).await;
    let calls = (0..20).map(|_| all_repositories(&*stage.service));
    let results = futures_util::future::join_all(calls).await;
    let is_wait = |failure: &Failure| matches!(failure.kind, FailureKind::Wait(3500..=3600));
    let waits = results.iter().filter(|result| result.as_ref().is_err_and(is_wait)).count();
    let arrived = stage.asked().await.len();
    assert!(arrived <= 4, "{arrived} arrived");
    assert_eq!(waits, 20 - (arrived - 1));
}

#[tokio::test]
async fn who_signed_out_leaves_no_answers() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    let list = json!([{ "full_name": "a/b", "private": false, "name": "b" }]);
    stage.on("GET", "/user/repos", ok(&list).insert_header("etag", "\"abc\"")).await;
    all_repositories(&*stage.service).await.unwrap();
    stage.network.forget(stage.service.account());
    all_repositories(&*stage.service).await.unwrap();
    all_repositories(&*stage.service).await.unwrap();
    let asked: Vec<_> = stage.asked().await.iter().map(|request| request.headers.contains_key("if-none-match")).collect();
    assert_eq!(asked, [false, false, true]);
}

#[tokio::test]
async fn nothing_new_costs_nothing() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    let list = json!([{ "full_name": "a/b", "private": false, "name": "b" }]);
    stage.once("GET", "/user/repos", ok(&list).insert_header("etag", "\"abc\"")).await;
    stage.on("GET", "/user/repos", ResponseTemplate::new(304)).await;
    let first = all_repositories(&*stage.service).await.unwrap();
    assert_eq!(all_repositories(&*stage.service).await.unwrap(), first);
    assert_eq!(first.0.len(), 1);
    let asked = stage.asked().await;
    assert!(!asked[0].headers.contains_key("if-none-match"));
    assert_eq!(asked[1].headers["if-none-match"], "\"abc\"");
}

#[tokio::test]
async fn at_most_four_are_asked_at_a_time() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    stage.always(ok(&json!([])).set_delay(Duration::from_millis(100))).await;
    let start = Instant::now();
    let calls = (0..9).map(|_| all_repositories(&*stage.service));
    assert!(futures_util::future::join_all(calls).await.iter().all(Result::is_ok));
    assert!(start.elapsed() >= Duration::from_millis(300));
}

#[tokio::test]
async fn the_words_of_a_refusal_are_clean() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    let words = format!("No\u{202e} {}\n<b>way</b> for {} at https://x:{}@github.com/a", "x".repeat(10), common::TOKEN, common::TOKEN);
    stage.always(status(422, &json!({ "message": words }))).await;
    let new = Given::of(ServiceKind::GitHub).new;
    let failure = stage.service.create(&new).await.unwrap_err();
    let clean = "No xxxxxxxxxx <b>way</b> for [hidden] at https://[hidden]@github.com/a";
    assert_eq!((failure.kind, failure.details.as_str()), (FailureKind::RefusedByRule(clean.to_owned()), clean));
}

#[tokio::test]
async fn odd_names_stay_names() {
    // A key as only a forged answer could have it leads nowhere else.
    for kind in ALL {
        let stage = Stage::of(kind).await;
        stage.always(status(404, &json!({}))).await;
        let mut here = repository(kind);
        here.key = "a/..?x=1#y".to_owned();
        let _ = stage.service.default_branch(&here).await;
        let _ = stage.service.checks(&here, &commit()).await;
        for request in stage.asked().await {
            let path = request.url.path();
            assert!(path.starts_with(stage.api()) || path == "/api/graphql", "{path}");
            assert!(!request.url.query_pairs().any(|(name, _)| name == "x"), "{}", request.url);
        }
    }
}
