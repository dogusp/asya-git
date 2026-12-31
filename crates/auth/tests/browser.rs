//! The way through the browser and back, for the services that have it.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::time::Duration;

use asya_for_git_auth::{AuthError, Client, Server, SignIn, Web};
use asya_for_git_model::ServiceKind;
use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, URL_SAFE_NO_PAD},
};
use common::{CLIENT, CLIENT_SECRET, Service, allow, come_back, ok, query, refusal, tokens, until, why};
use serde_json::json;
use sha2::{Digest as _, Sha256};
use wiremock::ResponseTemplate;

async fn start(service: &Service) -> SignIn {
    SignIn::start(&service.web, &service.server, &service.client()).await.unwrap()
}

/// Goes the whole way and gives the token request's fields and header.
async fn whole_way(service: &Service) -> (std::collections::HashMap<String, String>, Option<String>) {
    service.knows_the_user().await;
    service.once("POST", service.token_path(), ok(&tokens("first", Some(7200)))).await;
    let sign_in = start(service).await;
    assert_eq!(sign_in.code(), None);
    let address = sign_in.address().clone();
    let asked = query(&address);
    assert_eq!(asked["client_id"], CLIENT);
    assert_eq!(asked["response_type"], "code");
    assert_eq!(asked["code_challenge_method"], "S256");
    assert_eq!(asked["state"].len(), 43);
    assert!(!address.as_str().contains(CLIENT_SECRET));

    let (status, page) = allow(&address).await;
    assert_eq!(status, 200);
    assert!(page.contains("You can close this tab") && !page.contains("made-up-code"));
    let signed_in = sign_in.finish().await.unwrap();
    assert_eq!((signed_in.account().login.to_lowercase().as_str(), signed_in.account().name.as_str()), ("alexmoreau", "Alex Moreau"));

    let request = service.asked(service.token_path()).await.remove(0);
    let sent = common::form(&request);
    assert_eq!(sent["grant_type"], "authorization_code");
    assert_eq!(sent["code"], "made-up-code");
    assert_eq!(sent["redirect_uri"], asked["redirect_uri"]);
    assert_eq!(URL_SAFE_NO_PAD.encode(Sha256::digest(sent["code_verifier"].as_bytes())), asked["code_challenge"]);
    assert!(request.url.query().is_none(), "nothing secret stands in an address");
    (sent, request.headers.get("authorization").map(|value| value.to_str().unwrap().to_owned()))
}

#[tokio::test]
async fn gitlab_needs_no_secret() {
    let service = Service::gitlab().await;
    let (sent, basic) = whole_way(&service).await;
    assert_eq!((sent["client_id"].as_str(), sent.get("client_secret"), basic), (CLIENT, None, None));
}

#[tokio::test]
async fn gitlab_is_asked_for_little_and_knows_the_user() {
    let service = Service::gitlab().await;
    let sign_in = start(&service).await;
    assert_eq!(query(sign_in.address())["scope"], "api write_repository");
    drop(sign_in);
    let account = service.signed_in(Some(7200)).await.account().clone();
    assert_eq!(account.id.user, "7");
    assert_eq!(account.emails, ["7-alexmoreau@users.noreply.gitlab.com", "alex@site.example"]);
    assert_eq!(account.avatar.as_deref(), Some("https://gitlab.com/uploads/-/system/user/avatar/7/avatar.png"));
}

#[tokio::test]
async fn bitbucket_gets_id_and_secret_in_the_header() {
    let service = Service::bitbucket().await;
    let (sent, basic) = whole_way(&service).await;
    assert_eq!(basic, Some(format!("Basic {}", STANDARD.encode(format!("{CLIENT}:{CLIENT_SECRET}")))));
    assert!(!sent.contains_key("client_id") && !sent.contains_key("client_secret"));
    let account = service.signed_in(Some(7200)).await.account().clone();
    assert_eq!(account.id.user, "{00000000-0000-0000-0000-000000000007}");
    assert_eq!(account.emails, ["alex@site.example", "other@site.example"]);
    assert_eq!(account.avatar, None, "a picture of another service");
}

#[tokio::test]
async fn data_center_gets_the_servers_own_application() {
    let service = Service::data_center().await;
    let (sent, basic) = whole_way(&service).await;
    assert_eq!((sent["client_id"].as_str(), sent["client_secret"].as_str(), basic), (CLIENT, CLIENT_SECRET, None));
    let users = service.asked("/rest/api/latest/users").await;
    assert_eq!(users.len(), 2);
    assert_eq!(query(&users[1].url)["filter"], "alexmoreau");
}

#[tokio::test]
async fn data_center_finds_the_user_on_a_later_page_or_says_so() {
    let service = Service::data_center().await;
    let page = |name: &str, id: u64, next: Option<u64>| {
        let values = json!([{ "name": name, "id": id, "displayName": "Alex Moreau", "slug": name, "type": "NORMAL" }]);
        ok(&json!({ "values": values, "isLastPage": next.is_none(), "nextPageStart": next }))
            .insert_header("X-AUSERNAME", "alex%40site.example")
    };
    let users = "/rest/api/latest/users";
    for answer in [page("somebody", 1, Some(1)), page("another", 2, Some(100)), page("alex@site.example", 7, None)] {
        service.once("GET", users, answer).await;
    }
    service.on("POST", service.token_path(), ok(&tokens("first", Some(3600)))).await;
    let sign_in = start(&service).await;
    allow(sign_in.address()).await;
    let account = sign_in.finish().await.unwrap().account().clone();
    assert_eq!((account.id.user.as_str(), account.login.as_str()), ("7", "alex@site.example"));

    // Nobody of that name, and then no name at all.
    service.once("GET", users, page("somebody", 1, None)).await;
    service.once("GET", users, page("another", 2, None)).await;
    service.once("GET", users, ok(&json!({ "values": [] }))).await;
    for _ in 0..2 {
        let sign_in = start(&service).await;
        allow(sign_in.address()).await;
        assert!(matches!(why(sign_in).await, AuthError::Unexpected(_)));
    }
}

#[tokio::test]
async fn a_server_that_wants_a_secret_says_so_at_once() {
    for service in [Service::bitbucket().await, Service::data_center().await] {
        let error = SignIn::start(&service.web, &service.server, &Client::new(CLIENT).unwrap()).await.unwrap_err();
        assert_eq!(error, AuthError::NeedsClientSecret);
    }
}

#[tokio::test]
async fn the_answer_of_somebody_else_changes_nothing() {
    let service = Service::gitlab().await;
    service.knows_the_user().await;
    service.on("POST", service.token_path(), ok(&tokens("first", Some(7200)))).await;
    let sign_in = start(&service).await;
    let address = sign_in.address().clone();
    for fields in [&[("code", "evil"), ("state", "guessed")][..], &[("code", "evil")], &[("error", "access_denied")]] {
        assert_eq!(come_back(&address, fields).await.0, 400);
    }
    allow(&address).await;
    sign_in.finish().await.unwrap();
    assert_eq!(service.forms(service.token_path()).await[0]["code"], "made-up-code");
}

#[tokio::test]
async fn a_no_in_the_browser_is_a_no() {
    let service = Service::gitlab().await;
    for (word, error) in [("access_denied", AuthError::Denied), ("invalid_scope", AuthError::Refused("invalid_scope".to_owned()))] {
        let sign_in = start(&service).await;
        let state = query(sign_in.address())["state"].clone();
        let (status, page) = come_back(sign_in.address(), &[("error", word), ("error_description", "<b>x</b>"), ("state", &state)]).await;
        assert_eq!(status, 200);
        assert!(page.contains("Not signed in") && !page.contains("<b>"));
        assert_eq!(why(sign_in).await, error);
    }
    assert!(service.forms(service.token_path()).await.is_empty());
}

#[tokio::test]
async fn what_the_token_request_brings_is_told() {
    for (answer, error) in [
        (refusal(401, "invalid_client"), AuthError::Refused("invalid_client".to_owned())),
        (refusal(400, "invalid_grant"), AuthError::Refused("invalid_grant".to_owned())),
        (ResponseTemplate::new(500), AuthError::Trouble(500)),
        (ResponseTemplate::new(200).set_body_string("access_token=x"), AuthError::Unexpected("no JSON in answer to a token request")),
        (ok(&json!({ "token_type": "bearer" })), AuthError::Unexpected("no token")),
        (ok(&json!({ "access_token": "a\nb" })), AuthError::Unexpected("no token")),
        (ok(&json!({ "access_token": "a", "token_type": "mac" })), AuthError::Unexpected("a token of an unknown type")),
        (ResponseTemplate::new(400).set_body_json(json!({})), AuthError::Unexpected("a refusal without a reason")),
    ] {
        let service = Service::gitlab().await;
        service.on("POST", service.token_path(), answer).await;
        let sign_in = start(&service).await;
        allow(sign_in.address()).await;
        assert_eq!(why(sign_in).await, error);
    }
}

#[tokio::test]
async fn it_can_be_stopped_and_its_port_closes() {
    let service = Service::gitlab().await;
    let sign_in = start(&service).await;
    let address = query(sign_in.address())["redirect_uri"].clone();
    let port = url::Url::parse(&address).unwrap().port().unwrap();
    let stop = sign_in.stopper();
    let work = tokio::spawn(sign_in.finish());
    stop.stop();
    assert_eq!(work.await.unwrap().unwrap_err(), AuthError::Cancelled);
    let closed = async {
        while tokio::net::TcpStream::connect(("127.0.0.1", port)).await.is_ok() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(5), closed).await.unwrap();
}

#[tokio::test]
async fn a_browser_that_never_comes_back_is_not_waited_for_for_ever() {
    let service = Service::gitlab().await;
    // Ten minutes in tenths of milliseconds.
    let web = Web::stand_in([service.server.clone()], &service.mock.uri(), Duration::from_micros(100)).unwrap();
    let sign_in = SignIn::start(&web, &service.server, &service.client()).await.unwrap();
    assert_eq!(why(sign_in).await, AuthError::Expired);
}

#[tokio::test]
async fn neither_state_nor_verifier_is_used_twice() {
    let service = Service::gitlab().await;
    // One after the other, as only one can wait.
    let one = query(start(&service).await.address());
    let two = query(start(&service).await.address());
    assert_ne!(one["state"], two["state"]);
    assert_ne!(one["code_challenge"], two["code_challenge"]);
}

/// A hostile server sent the browser on to a public one with our id, and that answers at the address registered there.
#[tokio::test]
async fn an_own_server_never_gets_an_answer_meant_for_another() {
    for service in [Service::own_gitlab().await, Service::data_center().await] {
        service.knows_the_user().await;
        service.on("POST", service.token_path(), ok(&tokens("first", Some(7200)))).await;
        let sign_in = start(&service).await;
        let asked = query(sign_in.address());
        let own = format!("/server/{}/callback", service.server.host());
        assert!(asked["redirect_uri"].ends_with(&own), "{}", asked["redirect_uri"]);
        for path in ["/callback", "/callback/", "/server/other.example/callback"] {
            let mut elsewhere = url::Url::parse(&asked["redirect_uri"]).unwrap();
            elsewhere.set_path(path);
            let mut address = sign_in.address().clone();
            address.query_pairs_mut().clear().append_pair("redirect_uri", elsewhere.as_str());
            assert_eq!(come_back(&address, &[("code", "stolen"), ("state", &asked["state"])]).await.0, 404, "{path}");
        }
        assert!(service.asked(service.token_path()).await.is_empty());
        allow(sign_in.address()).await;
        sign_in.finish().await.unwrap();
        let sent = service.forms(service.token_path()).await;
        assert_eq!((sent.len(), sent[0]["code"].as_str()), (1, "made-up-code"));
        assert_eq!(sent[0]["redirect_uri"], asked["redirect_uri"]);
    }
}

#[tokio::test]
async fn an_answer_that_names_another_server_is_not_used() {
    let service = Service::own_gitlab().await;
    service.knows_the_user().await;
    service.on("POST", service.token_path(), ok(&tokens("first", Some(7200)))).await;
    let sign_in = start(&service).await;
    let state = query(sign_in.address())["state"].clone();
    let (_, page) = come_back(sign_in.address(), &[("code", "stolen"), ("state", &state), ("iss", "https://gitlab.com")]).await;
    assert!(page.contains("Not signed in"));
    assert_eq!(why(sign_in).await, AuthError::OtherServer);
    assert!(service.asked(service.token_path()).await.is_empty());

    let sign_in = start(&service).await;
    let state = query(sign_in.address())["state"].clone();
    come_back(sign_in.address(), &[("code", "made-up-code"), ("state", &state), ("iss", "https://git.example:8443")]).await;
    sign_in.finish().await.unwrap();
}

#[tokio::test]
async fn one_sign_in_waits_for_the_browser_at_a_time() {
    let service = Service::gitlab().await;
    let first = start(&service).await;
    let second = SignIn::start(&service.web, &service.server, &service.client()).await;
    assert_eq!(second.unwrap_err(), AuthError::AnotherSignIn);
    // Stopping it makes room at once, although its end is still on its way.
    let stop = first.stopper();
    let work = tokio::spawn(first.finish());
    stop.stop();
    drop(start(&service).await);
    assert_eq!(work.await.unwrap().unwrap_err(), AuthError::Cancelled);
}

#[tokio::test]
async fn tokens_of_a_sign_in_that_was_stopped_are_taken_back() {
    let service = Service::gitlab().await;
    service.on("POST", "/oauth/revoke", ok(&json!({}))).await;
    let slow = |body| ok(&body).set_delay(Duration::from_millis(200));
    // Stopped while the service makes the tokens, and then while it is asked whose they are.
    service.once("POST", service.token_path(), slow(tokens("first", Some(7200)))).await;
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    service.on("GET", "/api/v4/user", slow(json!({}))).await;
    for (at, taken) in [
        (service.token_path(), &["first-refresh", "first-access"][..]),
        ("/api/v4/user", &["first-refresh", "first-access", "second-refresh", "second-access"][..]),
    ] {
        let sign_in = start(&service).await;
        allow(sign_in.address()).await;
        let stop = sign_in.stopper();
        let work = tokio::spawn(sign_in.finish());
        until(async || !service.asked(at).await.is_empty()).await;
        stop.stop();
        assert_eq!(work.await.unwrap().unwrap_err(), AuthError::Cancelled);
        until(async || service.taken_back().await.len() == taken.len()).await;
        assert_eq!(service.taken_back().await, taken);
    }
}

#[tokio::test]
async fn tokens_nobody_keeps_are_taken_back() {
    let service = Service::gitlab().await;
    service.on("POST", "/oauth/revoke", ok(&json!({}))).await;
    // Nobody knows whose they are.
    service.once("GET", "/api/v4/user", ResponseTemplate::new(500)).await;
    service.once("POST", service.token_path(), ok(&tokens("lost", Some(7200)))).await;
    let sign_in = start(&service).await;
    allow(sign_in.address()).await;
    assert_eq!(why(sign_in).await, AuthError::Trouble(500));
    until(async || service.taken_back().await == ["lost-refresh", "lost-access"]).await;
    // The window was closed before the account was added.
    drop(service.signed_in(Some(7200)).await);
    until(async || service.taken_back().await == ["lost-refresh", "lost-access", "first-refresh", "first-access"]).await;
}

#[test]
fn the_public_services_ask_for_their_own_registration() {
    for kind in [ServiceKind::GitHub, ServiceKind::GitLab, ServiceKind::Bitbucket] {
        assert!(!asya_for_git_auth::scopes(kind).is_empty());
        assert!(Server::public(kind).unwrap().is_public());
    }
}
