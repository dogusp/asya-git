//! GitHub's device flow against a stand-in.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::time::{Duration, Instant};

use asya_for_git_auth::{AuthError, Client, Server, SignIn, Web};
use asya_for_git_model::{Host, ServiceKind};
use common::{CLIENT, Service, ok, refusal, tokens, why};
use serde_json::json;
use wiremock::ResponseTemplate;

const CODE: &str = "/login/device/code";
const TOKEN: &str = "/login/oauth/access_token";

/// Makes the answer to the question for a code.
type Make = Box<dyn Fn(&Service) -> ResponseTemplate>;

async fn start(service: &Service) -> Result<SignIn, AuthError> {
    SignIn::start(&service.web, &service.server, &service.client()).await
}

/// A sign-in whose code is shown and waits.
async fn waiting(service: &Service) -> SignIn {
    service.on("POST", CODE, ok(&service.device_code(1))).await;
    start(service).await.unwrap()
}

#[tokio::test]
async fn the_user_confirms_the_code_and_is_signed_in() {
    let service = Service::github().await;
    service.knows_the_user().await;
    service.once("POST", TOKEN, refusal(200, "authorization_pending")).await;
    service.once("POST", TOKEN, ok(&json!({ "error": "slow_down", "interval": 8 }))).await;
    service.once("POST", TOKEN, ResponseTemplate::new(502)).await;
    service.once("POST", TOKEN, ok(&tokens("first", Some(28_800)))).await;
    let sign_in = waiting(&service).await;
    let code = sign_in.code().unwrap();
    assert_eq!((code.text, code.server.as_str()), ("WDJB-MJHT", "github.com"));
    assert!(!format!("{code:?} {sign_in:?}").contains("WDJB"));
    assert_eq!(sign_in.address().as_str(), format!("{}/login/device", service.mock.uri()));

    let began = Instant::now();
    let signed_in = sign_in.finish().await.unwrap();
    // 1, 1, 8 and 13 waiting seconds of ten milliseconds each.
    assert!(began.elapsed() >= Duration::from_millis(230), "{:?}", began.elapsed());

    let account = signed_in.account();
    assert_eq!((account.id.user.as_str(), account.login.as_str(), account.name.as_str()), ("7", "alexmoreau", "Alex Moreau"));
    assert_eq!(account.id.host.as_str(), "github.com");
    assert_eq!(account.emails, ["7+alexmoreau@users.noreply.github.com", "alex@site.example"]);
    assert_eq!(account.avatar.as_deref(), Some("https://avatars.githubusercontent.com/u/7?v=4"));

    let asked = service.forms(CODE).await;
    assert_eq!(asked.len(), 1);
    assert_eq!(asked[0]["client_id"], CLIENT);
    assert_eq!(asked[0]["scope"], "repo workflow read:org user:email offline_access");
    let polls = service.forms(TOKEN).await;
    assert_eq!(polls.len(), 4);
    for poll in polls {
        assert_eq!(poll["grant_type"], "urn:ietf:params:oauth:grant-type:device_code");
        assert_eq!(poll["device_code"], "made-up-device-code");
        assert_eq!(poll["client_id"], CLIENT);
        assert_eq!(poll.len(), 3, "nothing more is sent, above all no secret");
    }
    let who = service.asked("/api-host/user").await;
    assert_eq!(who[0].headers["authorization"], "Bearer first-access");
    assert!(who[0].headers["user-agent"].to_str().unwrap().starts_with("asya-for-git/"));
}

#[tokio::test]
async fn enterprise_server_has_its_own_addresses_and_may_know_no_end() {
    let service = Service::start(Server::own(ServiceKind::GitHub, Host::parse("git.example").unwrap()).unwrap()).await;
    service.once("POST", TOKEN, ok(&tokens("first", None))).await;
    service.on("GET", "/api/v3/user", ok(&common::github_user())).await;
    // The right to read addresses may be missing.
    service.on("GET", "/api/v3/user/emails", ResponseTemplate::new(404)).await;
    let signed_in = waiting(&service).await.finish().await.unwrap();
    assert_eq!(signed_in.account().id.host.as_str(), "git.example");
    assert!(signed_in.account().emails.is_empty());
    assert_eq!(signed_in.account().avatar, None, "a picture of another server");
}

#[tokio::test]
async fn what_the_user_and_the_service_say_ends_it() {
    for (word, error) in [
        ("access_denied", AuthError::Denied),
        ("expired_token", AuthError::Expired),
        ("incorrect_device_code", AuthError::Refused("incorrect_device_code".to_owned())),
        ("<b>Words</b>", AuthError::Refused("unknown".to_owned())),
    ] {
        let service = Service::github().await;
        service.on("POST", TOKEN, refusal(200, word)).await;
        assert_eq!(why(waiting(&service).await).await, error);
    }
}

#[tokio::test]
async fn a_code_nobody_confirms_ends() {
    let service = Service::github().await;
    service.on("POST", TOKEN, refusal(200, "authorization_pending")).await;
    let mut code = service.device_code(1);
    code["expires_in"] = json!(5);
    service.on("POST", CODE, ok(&code)).await;
    assert_eq!(why(start(&service).await.unwrap()).await, AuthError::Expired);
    assert!(service.forms(TOKEN).await.len() <= 4);
}

#[tokio::test]
async fn it_can_be_stopped() {
    let service = Service::github().await;
    service.on("POST", TOKEN, refusal(200, "authorization_pending")).await;
    let sign_in = waiting(&service).await;
    let stop = sign_in.stopper();
    let work = tokio::spawn(sign_in.finish());
    tokio::time::sleep(Duration::from_millis(30)).await;
    stop.stop();
    assert_eq!(work.await.unwrap().unwrap_err(), AuthError::Cancelled);
    let asked = service.forms(TOKEN).await.len();
    tokio::time::sleep(Duration::from_millis(60)).await;
    assert_eq!(service.forms(TOKEN).await.len(), asked, "nobody asks any more");
}

#[tokio::test]
async fn no_code_is_told() {
    let device = |change: fn(&mut serde_json::Value)| {
        move |service: &Service| {
            let mut code = service.device_code(5);
            change(&mut code);
            ok(&code)
        }
    };
    let cases: Vec<(Make, AuthError)> = vec![
        (Box::new(|_| refusal(400, "device_flow_disabled")), AuthError::Refused("device_flow_disabled".to_owned())),
        (Box::new(|_| ResponseTemplate::new(404).set_body_json(json!({ "error": "Not Found" }))), AuthError::Refused("unknown".to_owned())),
        (
            Box::new(|_| ResponseTemplate::new(200).set_body_string("<html>")),
            AuthError::Unexpected("no JSON in answer to the question for a code"),
        ),
        (Box::new(|_| ResponseTemplate::new(503)), AuthError::Trouble(503)),
        (Box::new(|_| ResponseTemplate::new(429).insert_header("retry-after", "9")), AuthError::Wait(Some(Duration::from_secs(9)))),
        (Box::new(device(|code| code["user_code"] = json!("<script>"))), AuthError::Unexpected("a code that nobody can type")),
        (
            Box::new(device(|code| code["verification_uri"] = json!("https://evil.example/login/device"))),
            AuthError::Unexpected("an address for the code at another server"),
        ),
        (Box::new(device(|code| code["device_code"] = json!(null))), AuthError::Unexpected("no code")),
    ];
    for (answer, error) in cases {
        let service = Service::github().await;
        service.on("POST", CODE, answer(&service)).await;
        assert_eq!(start(&service).await.unwrap_err(), error);
    }
}

#[tokio::test]
async fn a_redirect_is_not_followed() {
    let service = Service::github().await;
    let away = format!("{}/elsewhere", service.mock.uri());
    service.on("POST", CODE, ResponseTemplate::new(307).insert_header("location", away.as_str())).await;
    assert!(matches!(start(&service).await.unwrap_err(), AuthError::Unexpected(_)));
    assert!(service.asked("/elsewhere").await.is_empty());
}

#[tokio::test]
async fn an_answer_without_end_is_cut_off() {
    let service = Service::github().await;
    service.on("POST", CODE, ResponseTemplate::new(200).set_body_bytes(vec![b' '; 2 * 1024 * 1024])).await;
    assert_eq!(start(&service).await.unwrap_err(), AuthError::Unexpected("far too long an answer"));
}

#[tokio::test]
async fn a_server_that_is_not_there_is_offline() {
    // A port that was free a moment ago.
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let server = Server::public(ServiceKind::GitHub).unwrap();
    let web = Web::stand_in([server.clone()], &format!("http://127.0.0.1:{port}"), Duration::from_millis(10)).unwrap();
    assert_eq!(SignIn::start(&web, &server, &Client::new(CLIENT).unwrap()).await.unwrap_err(), AuthError::Offline);
}

#[tokio::test]
async fn only_a_dead_token_ends_a_sign_in_at_the_list_of_addresses() {
    for (answer, is_good) in [
        (ResponseTemplate::new(403), true),
        (ResponseTemplate::new(429).insert_header("retry-after", "60"), true),
        (ResponseTemplate::new(503), true),
        (ResponseTemplate::new(302), true),
        (ResponseTemplate::new(200).set_body_string("no JSON"), true),
        (ResponseTemplate::new(401), false),
    ] {
        let service = Service::github().await;
        service.on("POST", TOKEN, ok(&tokens("first", None))).await;
        service.on("GET", "/api-host/user", ok(&common::github_user())).await;
        service.on("GET", "/api-host/user/emails", answer).await;
        match waiting(&service).await.finish().await {
            Ok(signed_in) => {
                assert!(is_good);
                assert_eq!(signed_in.account().emails, ["7+alexmoreau@users.noreply.github.com"]);
            }
            Err(error) => assert!(!is_good && matches!(error, AuthError::Unexpected(_)), "{error:?}"),
        }
    }
}

#[tokio::test]
async fn a_token_the_api_does_not_take_is_no_sign_in() {
    let service = Service::github().await;
    service.on("POST", TOKEN, ok(&tokens("first", None))).await;
    service.on("GET", "/api-host/user", ResponseTemplate::new(401)).await;
    assert!(matches!(why(waiting(&service).await).await, AuthError::Unexpected(_)));
}
