//! A token goes to the API of its own server and nowhere else, whatever an answer says; and one that died is renewed once.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use asya_for_git_model::{Failure, FailureKind, ServiceKind};
use common::{SECOND, Stage, TOKEN, all_repositories, ok, repository, server, signed_in, status};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{any, header, method, path},
};

const ALL: [ServiceKind; 4] = [ServiceKind::GitHub, ServiceKind::GitLab, ServiceKind::Bitbucket, ServiceKind::BitbucketDataCenter];

/// Somebody else's server, which answers whatever it is asked.
async fn stranger() -> MockServer {
    let stranger = MockServer::start().await;
    Mock::given(any()).respond_with(ok(&json!([]))).mount(&stranger).await;
    stranger
}

/// The first page of each service's list of repositories, whose next one lies at `next`.
async fn list_with_next(stage: &Stage, next: &str) {
    match stage.kind {
        ServiceKind::GitHub | ServiceKind::GitLab => {
            let at = if stage.kind == ServiceKind::GitHub { "/user/repos" } else { "/projects" };
            stage.on("GET", at, ok(&json!([])).insert_header("link", format!("<{next}>; rel=\"next\"").as_str())).await;
        }
        ServiceKind::Bitbucket => stage.get("/user/workspaces", json!({ "values": [], "next": next })).await,
        ServiceKind::BitbucketDataCenter => unreachable!("it gives numbers and no addresses"),
    }
}

#[tokio::test]
async fn a_next_page_elsewhere_is_not_opened() {
    let stranger = stranger().await;
    for kind in [ServiceKind::GitHub, ServiceKind::GitLab, ServiceKind::Bitbucket] {
        let own = Stage::of(kind).await;
        let port = own.mock.address().port();
        for next in [
            // Another server, one that looks like it, one with a name in front, and the same one outside of its API.
            format!("http://localhost:{}{}/x", stranger.address().port(), own.api()),
            format!("http://127.0.0.1.evil.example:{port}{}/x", own.api()),
            format!("http://127.0.0.1:{port}@{}{}/x", stranger.address(), own.api()),
            format!("http://127.0.0.1:{port}/elsewhere"),
            format!("http://127.0.0.1:{port}{}/../elsewhere", own.api()),
            format!("{}/x", own.api()),
            "javascript:alert(1)".to_owned(),
            "nonsense".to_owned(),
        ] {
            let stage = Stage::of(kind).await;
            let next = next.replace(&format!(":{port}"), &format!(":{}", stage.mock.address().port()));
            list_with_next(&stage, &next).await;
            let failure = all_repositories(&*stage.service).await.unwrap_err();
            assert_eq!(failure.kind, FailureKind::Unknown, "{kind:?} {next}");
            assert!(failure.details.contains("another server"), "{failure:?}");
            assert_eq!(stage.asked().await.len(), 1, "{kind:?} {next}");
        }
    }
    assert!(stranger.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let stranger = stranger().await;
    for kind in ALL {
        for code in [301, 302, 303, 307, 308] {
            let stage = Stage::of(kind).await;
            let to = format!("{}{}/x", stranger.uri(), stage.api());
            stage.always(ResponseTemplate::new(code).insert_header("location", to.as_str())).await;
            let here = repository(kind);
            let failure: Failure = stage.service.repository(&here.https).await.unwrap_err();
            assert_eq!(failure.kind, FailureKind::NotFound, "{kind:?} {code}");
            assert!(failure.details.contains("not opened"), "{failure:?}");
            assert!(stage.service.create(&new(kind)).await.is_err());
            // Not even at the same server: nobody checked where it leads.
            let paths: Vec<_> = stage.asked().await.iter().map(|request| request.url.path().to_owned()).collect();
            assert!(!paths.contains(&format!("{}/x", stage.api())), "{paths:?}");
        }
    }
    assert!(stranger.received_requests().await.unwrap().is_empty());
}

fn new(kind: ServiceKind) -> asya_for_git_model::NewRepository {
    asya_for_git_model::NewRepository {
        owner: if kind == ServiceKind::GitLab { "user" } else { "PRJ" }.to_owned(),
        name: "lighthouse".to_owned(),
        description: String::new(),
        visibility: asya_for_git_model::Visibility::Private,
    }
}

#[tokio::test]
async fn a_dead_token_is_renewed_once() {
    for kind in ALL {
        // GitHub's have no end and are not renewed.
        if kind == ServiceKind::GitHub {
            continue;
        }
        let mock = MockServer::start().await;
        let service = signed_in(server(kind), &mock.uri(), Some("first-refresh")).await;
        let renewed = |access: &str| json!({ "access_token": access, "token_type": "bearer", "expires_in": 7200, "refresh_token": "next-refresh", "scope": "" });
        Mock::given(method("POST")).respond_with(ok(&renewed("second-access"))).with_priority(3).mount(&mock).await;
        let empty: Value = if kind == ServiceKind::GitLab { json!([]) } else { json!({ "values": [], "isLastPage": true }) };
        Mock::given(header("authorization", "Bearer second-access")).respond_with(ok(&empty)).with_priority(2).mount(&mock).await;
        let refusal = status(401, &json!({ "message": "401 Unauthorized" }));
        Mock::given(any()).respond_with(refusal.clone()).with_priority(9).mount(&mock).await;
        assert!(all_repositories(&*service).await.unwrap().0.is_empty(), "{kind:?}");
        let count = async |verb: &str| mock.received_requests().await.unwrap().iter().filter(|it| it.method.as_str() == verb).count();
        assert_eq!(count("POST").await, 1, "{kind:?}");
        // The new one is refused as well: no third.
        mock.reset().await;
        Mock::given(method("POST")).respond_with(ok(&renewed("third-access"))).with_priority(3).mount(&mock).await;
        Mock::given(any()).respond_with(refusal).with_priority(9).mount(&mock).await;
        let failure = all_repositories(&*service).await.unwrap_err();
        assert!(matches!(failure.kind, FailureKind::SignIn(_)), "{kind:?} {failure:?}");
        assert_eq!((count("POST").await, count("GET").await), (1, 2), "{kind:?}");
        assert!(!format!("{failure:?}").contains("-access"));
    }
}

#[tokio::test]
async fn pictures_are_fetched_without_a_sign_in() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    let here = "/picture-host/avatars.githubusercontent.com/u";
    let answer = |at: &str, answer: ResponseTemplate| Mock::given(path(format!("{here}/{at}"))).respond_with(answer).mount(&stage.mock);
    let png = |kind: &str| ResponseTemplate::new(200).set_body_raw(vec![0x89, b'P', b'N', b'G'], kind);
    let moved = |to: &str| ResponseTemplate::new(302).insert_header("location", to);
    answer("7", png("image/png")).await;
    answer("svg", png("image/svg+xml")).await;
    answer("page", png("text/html")).await;
    answer("large", ResponseTemplate::new(200).set_body_raw(vec![0; 2 * 1024 * 1024], "image/png")).await;
    answer("moved", moved("7")).await;
    answer("round", moved("https://avatars.githubusercontent.com/u/round")).await;
    answer("away", moved("https://secure.gravatar.com/avatar/00")).await;
    answer("down", moved("http://avatars.githubusercontent.com/u/7")).await;
    let fetch = async |at: &str| stage.service.picture(&format!("https://avatars.githubusercontent.com/u/{at}")).await;
    for at in ["7?s=96&v=4", "moved"] {
        let picture = fetch(at).await.unwrap();
        assert_eq!((picture.kind.as_str(), picture.bytes.as_slice()), ("image/png", [0x89, b'P', b'N', b'G'].as_slice()));
    }
    for at in ["svg", "page", "large", "round", "away", "down"] {
        assert_eq!(fetch(at).await.unwrap_err().kind, FailureKind::Unknown, "{at}");
    }
    assert_eq!(fetch("missing").await.unwrap_err().kind, FailureKind::NotFound);
    for other in ["https://secure.gravatar.com/avatar/00", "http://avatars.githubusercontent.com/u/7", "file:///etc/passwd", ""] {
        assert_eq!(stage.service.picture(other).await.unwrap_err().kind, FailureKind::Unknown, "{other}");
    }
    for request in stage.asked().await {
        assert!(request.url.path().starts_with(here), "{}", request.url);
        assert!(!request.headers.contains_key("authorization"));
        assert!(!format!("{:?}", request.headers).contains(TOKEN));
    }
}

#[tokio::test]
async fn a_call_that_is_dropped_is_stopped() {
    let stage = Stage::of(ServiceKind::GitHub).await;
    // Without the end it would be asked three times.
    stage.always(ResponseTemplate::new(503).set_delay(SECOND * 10)).await;
    let list = stage.service.repositories(None);
    assert!(tokio::time::timeout(SECOND * 5, list).await.is_err());
    tokio::time::sleep(SECOND * 60).await;
    assert!(stage.asked().await.len() <= 1);
}
