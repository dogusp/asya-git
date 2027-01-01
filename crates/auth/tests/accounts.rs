//! Keeping, renewing, giving out and signing out, against a stand-in.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use asya_for_git_auth::{Accounts, AuthError, Kept, Pass, Revoked, Web};
use asya_for_git_model::{AccountId, RemoteAddress};
use asya_for_git_system::secrets::SecretStoreError;
use common::{CLIENT, CLIENT_SECRET, Service, Store, ok, refusal, tokens, until};
use serde_json::json;
use url::Url;
use wiremock::ResponseTemplate;

fn remote(text: &str) -> RemoteAddress {
    RemoteAddress::parse(text).unwrap()
}

/// What `git` gets at the account's own host.
async fn git(accounts: &Accounts, id: &AccountId) -> Result<Pass, AuthError> {
    accounts.for_git(id, &remote(&format!("https://{}/harbour-team/lighthouse.git", id.host))).await
}

fn told(pass: &Pass) -> (&str, &str) {
    (pass.user(), pass.token().expose())
}

/// Seconds since 1970, so many from now.
fn from_now(seconds: i64) -> i64 {
    i64::try_from(SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs()).unwrap() + seconds
}

/// The app starts anew with what is in the store.
fn again(service: &Service, store: &Arc<Store>) -> Accounts {
    Accounts::new(service.web.clone(), store.clone())
}

#[tokio::test]
async fn each_service_gets_the_name_it_wants() {
    for (service, user) in [
        (Service::github().await, "alexmoreau"),
        (Service::gitlab().await, "oauth2"),
        (Service::bitbucket().await, "x-token-auth"),
        (Service::data_center().await, "AlexMoreau"),
    ] {
        let (accounts, store, id) = service.accounts(Some(7200)).await;
        assert_eq!(told(&git(&accounts, &id).await.unwrap()), (user, "first-access"));
        // The same after a new start, without asking the service.
        let asked = service.asked(service.token_path()).await.len();
        assert_eq!(told(&git(&again(&service, &store), &id).await.unwrap()), (user, "first-access"));
        assert_eq!(service.asked(service.token_path()).await.len(), asked);
    }
}

#[tokio::test]
async fn a_token_reaches_only_its_own_server() {
    let service = Service::github().await;
    let (accounts, _, id) = service.accounts(None).await;
    for address in [
        "https://gitlab.com/o/r.git",
        "https://github.com.evil.example/o/r.git",
        "https://github.com:8443/o/r.git",
        "http://github.com/o/r.git",
        "ssh://git@github.com/o/r.git",
        "git@github.com:o/r.git",
        "https://gist.github.com/o/r.git",
        "/srv/github.com/r",
    ] {
        assert_eq!(accounts.for_git(&id, &remote(address)).await.unwrap_err(), AuthError::NotItsServer, "{address}");
    }
    let api = accounts.api(&id);
    let good = Url::parse(&format!("{api}/user/repos")).unwrap();
    assert_eq!(accounts.for_api(&id, &good).await.unwrap().authorization().unwrap(), "Bearer first-access");
    for address in ["https://api.github.com/user".to_owned(), "https://evil.example/".to_owned(), format!("{}/user", service.mock.uri())] {
        assert_eq!(accounts.for_api(&id, &Url::parse(&address).unwrap()).await.unwrap_err(), AuthError::NotItsServer, "{address}");
    }
}

#[tokio::test]
async fn a_header_hides_its_token() {
    let service = Service::github().await;
    let (accounts, _, id) = service.accounts(None).await;
    let pass = git(&accounts, &id).await.unwrap();
    let header = pass.authorization().unwrap();
    assert!(header.is_sensitive());
    assert!(!format!("{pass:?} {header:?}").contains("first-access"));
}

#[tokio::test]
async fn an_old_token_is_renewed_and_the_new_pair_is_stored_first() {
    for service in [Service::github().await, Service::gitlab().await, Service::bitbucket().await, Service::data_center().await] {
        let (accounts, store, id) = service.accounts(Some(0)).await;
        let redirect = store.only().unwrap().1["redirect"].clone();
        service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
        assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
        let (_, kept) = store.only().unwrap();
        assert_eq!((kept["access"].as_str(), kept["refresh"].as_str()), (Some("second-access"), Some("second-refresh")));

        let request = service.asked(service.token_path()).await.pop().unwrap();
        let sent = common::form(&request);
        assert_eq!((sent["grant_type"].as_str(), sent["refresh_token"].as_str()), ("refresh_token", "first-refresh"));
        let kind = service.server.kind().name();
        match kind {
            "GitHub" => assert_eq!((sent["client_id"].as_str(), sent.len()), (CLIENT, 3)),
            "GitLab" => {
                assert_eq!(sent["client_id"], CLIENT);
                assert_eq!(json!(sent["redirect_uri"]), redirect, "GitLab compares it");
            }
            "Bitbucket" => assert!(request.headers.contains_key("authorization") && !sent.contains_key("client_secret")),
            _ => assert_eq!((sent["client_secret"].as_str(), json!(sent["redirect_uri"])), (CLIENT_SECRET, redirect)),
        }
        // Good for a while now.
        git(&accounts, &id).await.unwrap();
        assert_eq!(
            service.asked(service.token_path()).await.iter().filter(|r| r.body.windows(13).any(|part| part == b"refresh_token")).count(),
            1
        );
    }
}

#[tokio::test]
async fn many_at_once_renew_once() {
    let service = Service::gitlab().await;
    let (accounts, _, id) = service.accounts(Some(0)).await;
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200))).set_delay(Duration::from_millis(100))).await;
    // A second renewal would spoil the first.
    service.on("POST", service.token_path(), refusal(400, "invalid_grant")).await;
    let accounts = Arc::new(accounts);
    let work: Vec<_> = (0..20)
        .map(|_| {
            let (accounts, id) = (Arc::clone(&accounts), id.clone());
            tokio::spawn(async move { git(&accounts, &id).await.map(|pass| pass.token().expose().to_owned()) })
        })
        .collect();
    for one in work {
        assert_eq!(one.await.unwrap(), Ok("second-access".to_owned()));
    }
    assert_eq!(service.asked(service.token_path()).await.len(), 2);
}

#[tokio::test]
async fn a_renewal_is_kept_even_if_nobody_waits_for_it() {
    let service = Service::gitlab().await;
    let (accounts, store, id) = service.accounts(Some(0)).await;
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200))).set_delay(Duration::from_millis(200))).await;
    // The push is stopped while the service is answering.
    assert!(tokio::time::timeout(Duration::from_millis(50), git(&accounts, &id)).await.is_err());
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
    assert_eq!(store.only().unwrap().1["refresh"], "second-refresh");
}

#[tokio::test]
async fn a_refused_renewal_means_sign_in_again_and_deletes_nothing() {
    for (service, word) in [
        (Service::github().await, "bad_refresh_token"),
        (Service::gitlab().await, "invalid_grant"),
        (Service::data_center().await, "invalid_client"),
    ] {
        let (accounts, store, id) = service.accounts(Some(0)).await;
        service.on("POST", service.token_path(), refusal(400, word)).await;
        assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::SignInAgain);
        assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::SignInAgain);
        assert_eq!(service.asked(service.token_path()).await.len(), 2, "a dead token is not sent again");
        assert!(store.only().is_some());
        // At an own server nobody has to type the application's id again.
        assert_eq!(accounts.client(&id).await.unwrap().id(), CLIENT);
    }
}

#[tokio::test]
async fn being_offline_is_something_else() {
    let service = Service::gitlab().await;
    let (accounts, _, id) = service.accounts(Some(0)).await;
    service.once("POST", service.token_path(), ResponseTemplate::new(503)).await;
    service.once("POST", service.token_path(), ResponseTemplate::new(429).insert_header("retry-after", "30")).await;
    service.once("POST", service.token_path(), refusal(400, "temporarily_unavailable")).await;
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::Trouble(503));
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::Wait(Some(Duration::from_secs(30))));
    // Not asked before that is over: thirty seconds of ten milliseconds.
    let asked = service.asked(service.token_path()).await.len();
    assert!(matches!(git(&accounts, &id).await.unwrap_err(), AuthError::Wait(Some(_))));
    assert_eq!(service.asked(service.token_path()).await.len(), asked);
    tokio::time::sleep(Duration::from_millis(350)).await;
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::Refused("temporarily_unavailable".to_owned()));
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
}

/// A sign-in in the store whose token still lasts a minute of its two hours.
async fn nearly_over(service: &Service) -> (Arc<Store>, AccountId) {
    let (_, store, id) = service.accounts(Some(7200)).await;
    let (key, mut kept) = store.only().unwrap();
    kept["ends"] = json!(from_now(60));
    store.put(&key, &kept.to_string());
    (store, id)
}

#[tokio::test]
async fn a_token_is_renewed_early_but_serves_to_its_end() {
    let service = Service::gitlab().await;
    let (store, id) = nearly_over(&service).await;

    service.once("POST", service.token_path(), ResponseTemplate::new(502)).await;
    let accounts = again(&service, &store);
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "first-access");
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
}

#[tokio::test]
async fn the_last_minute_of_a_refused_sign_in_is_used_once() {
    let service = Service::gitlab().await;
    let (store, id) = nearly_over(&service).await;
    let accounts = again(&service, &store);
    service.on("POST", service.token_path(), refusal(400, "invalid_grant")).await;
    let before = service.asked(service.token_path()).await.len();
    let pass = git(&accounts, &id).await.unwrap();
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "first-access");
    assert_eq!(service.asked(service.token_path()).await.len(), before + 1);
    accounts.refused(&id, &pass).await;
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::SignInAgain);
}

#[tokio::test]
async fn a_token_the_server_does_not_take_is_renewed() {
    let service = Service::gitlab().await;
    let (accounts, _, id) = service.accounts(Some(7200)).await;
    let first = git(&accounts, &id).await.unwrap();
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    accounts.refused(&id, &first).await;
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
    // Somebody who had the old one is told as well: the new one stays.
    accounts.refused(&id, &first).await;
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
}

#[tokio::test]
async fn a_token_without_end_that_is_refused_is_over() {
    let service = Service::github().await;
    let (accounts, _, id) = service.accounts(None).await;
    let pass = git(&accounts, &id).await.unwrap();
    accounts.refused(&id, &pass).await;
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::SignInAgain);
    // Signing in again mends it.
    assert_eq!(accounts.add(service.signed_in(None).await).await, Ok(Kept::InStore));
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "first-access");
}

#[tokio::test]
async fn without_a_store_the_sign_in_lasts_until_the_app_closes() {
    let service = Service::gitlab().await;
    let store = Arc::new(Store::default());
    store.fail(Some(SecretStoreError::Unavailable));
    let accounts = again(&service, &store);
    let signed_in = service.signed_in(Some(7200)).await;
    let id = signed_in.account().id.clone();
    assert_eq!(accounts.add(signed_in).await, Ok(Kept::UntilExit));
    assert_eq!(accounts.kept(&id).await, Ok(Kept::UntilExit));
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "first-access");
    assert_eq!(git(&again(&service, &store), &id).await.unwrap_err(), AuthError::StoreUnavailable);
    store.fail(None);
    assert_eq!(git(&again(&service, &store), &id).await.unwrap_err(), AuthError::SignInAgain);
}

#[tokio::test]
async fn a_new_pair_that_can_not_be_stored_is_used_and_told() {
    let service = Service::gitlab().await;
    let (accounts, store, id) = service.accounts(Some(0)).await;
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    store.fail(Some(SecretStoreError::Other("the disk is full".to_owned())));
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "second-access");
    assert_eq!(accounts.kept(&id).await, Ok(Kept::UntilExit));
}

/// A stand-in whose waiting seconds are so short that a minute is over at once.
fn quick(service: &Service, second: Duration) -> Web {
    Web::stand_in([service.server.clone()], &service.mock.uri(), second).unwrap()
}

#[tokio::test]
async fn what_could_not_be_stored_is_stored_later() {
    let service = Service::gitlab().await;
    let (_, store, id) = service.accounts(Some(0)).await;
    let accounts = Accounts::new(quick(&service, Duration::from_micros(100)), store.clone());
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    // Read while the store still answers.
    assert_eq!(accounts.kept(&id).await, Ok(Kept::InStore));
    store.fail(Some(SecretStoreError::Unavailable));
    git(&accounts, &id).await.unwrap();
    assert_eq!(accounts.kept(&id).await, Ok(Kept::UntilExit));
    store.fail(None);
    until(async || {
        git(&accounts, &id).await.unwrap();
        accounts.kept(&id).await == Ok(Kept::InStore)
    })
    .await;
    assert_eq!(store.only().unwrap().1["refresh"], "second-refresh");
    let writes = store.writes();
    git(&accounts, &id).await.unwrap();
    accounts.settle().await;
    assert_eq!(store.writes(), writes, "once is enough");
}

#[tokio::test]
async fn a_store_that_failed_is_not_asked_at_every_question() {
    for error in [SecretStoreError::Unavailable, SecretStoreError::Denied] {
        let service = Service::gitlab().await;
        let (_, store, id) = service.accounts(Some(7200)).await;
        let is_denied = error == SecretStoreError::Denied;
        // A minute is two seconds here, and the hour after a no two minutes.
        let accounts = Accounts::new(quick(&service, Duration::from_micros(33_333)), store.clone());
        store.fail(Some(error));
        assert_eq!(accounts.add(service.signed_in(Some(7200)).await).await, Ok(Kept::UntilExit));
        let writes = store.writes();
        for _ in 0..5 {
            git(&accounts, &id).await.unwrap();
        }
        assert_eq!(store.writes(), writes);
        tokio::time::sleep(Duration::from_millis(2100)).await;
        git(&accounts, &id).await.unwrap();
        // At the end once more, but nobody who said no is asked again.
        store.fail(None);
        accounts.settle().await;
        assert_eq!(accounts.kept(&id).await, Ok(if is_denied { Kept::UntilExit } else { Kept::InStore }));
        assert_eq!(store.writes() == writes, is_denied);
    }
}

#[tokio::test]
async fn the_app_can_wait_for_a_renewal_before_it_closes() {
    let service = Service::gitlab().await;
    let (accounts, store, id) = service.accounts(Some(0)).await;
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200))).set_delay(Duration::from_millis(200))).await;
    assert!(tokio::time::timeout(Duration::from_millis(50), git(&accounts, &id)).await.is_err());
    assert_eq!(store.only().unwrap().1["refresh"], "first-refresh");
    tokio::time::timeout(Duration::from_secs(5), accounts.settle()).await.unwrap();
    assert_eq!(store.only().unwrap().1["refresh"], "second-refresh");
}

#[tokio::test]
async fn a_new_sign_in_gives_the_old_tokens_back() {
    let service = Service::gitlab().await;
    service.on("POST", "/oauth/revoke", ok(&json!({}))).await;
    let (_, store, id) = service.accounts(Some(7200)).await;
    let (key, mut kept) = store.only().unwrap();
    (kept["access"], kept["refresh"]) = (json!("old-access"), json!("old-refresh"));
    store.put(&key, &kept.to_string());
    // Even when the app was started anew in between and never used the old ones.
    let accounts = again(&service, &store);
    assert_eq!(accounts.add(service.signed_in(Some(7200)).await).await, Ok(Kept::InStore));
    accounts.settle().await;
    assert_eq!(service.taken_back().await, ["old-refresh", "old-access"]);
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "first-access");
    // The same tokens once more are not taken from under the user.
    accounts.add(service.signed_in(Some(7200)).await).await.unwrap();
    accounts.settle().await;
    assert_eq!(service.taken_back().await.len(), 2);
}

#[tokio::test]
async fn a_store_that_was_locked_is_asked_again() {
    let service = Service::gitlab().await;
    let (_, store, id) = service.accounts(Some(7200)).await;
    let accounts = again(&service, &store);
    store.fail(Some(SecretStoreError::Denied));
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::StoreDenied);
    store.fail(None);
    assert_eq!(git(&accounts, &id).await.unwrap().token().expose(), "first-access");
}

#[tokio::test]
async fn what_the_store_has_from_elsewhere_is_left_alone() {
    let service = Service::gitlab().await;
    let (_, store, id) = service.accounts(Some(7200)).await;
    let (key, mut kept) = store.only().unwrap();
    kept["version"] = json!(2);
    store.put(&key, &kept.to_string());
    assert_eq!(git(&again(&service, &store), &id).await.unwrap_err(), AuthError::SignInAgain);
    assert_eq!(store.only().unwrap().1["version"], 2);
}

#[tokio::test]
async fn signing_out_takes_the_tokens_back_and_deletes_them() {
    let gitlab = Service::gitlab().await;
    gitlab.on("POST", "/oauth/revoke", ok(&json!({}))).await;
    let (accounts, store, id) = gitlab.accounts(Some(7200)).await;
    assert_eq!(accounts.sign_out(&id).await, Ok(Revoked::Yes));
    let sent = gitlab.forms("/oauth/revoke").await;
    assert_eq!(sent.iter().map(|form| form["token"].as_str()).collect::<Vec<_>>(), ["first-refresh", "first-access"]);
    assert!(sent.iter().all(|form| form["client_id"] == CLIENT));
    assert!(store.only().is_none());

    for service in [Service::github().await, Service::bitbucket().await, Service::data_center().await] {
        let (accounts, store, id) = service.accounts(Some(7200)).await;
        assert_eq!(accounts.sign_out(&id).await, Ok(Revoked::NotOffered));
        assert!(store.only().is_none());
    }
}

#[tokio::test]
async fn signing_out_deletes_whatever_the_service_says() {
    let service = Service::gitlab().await;
    service.on("POST", "/oauth/revoke", ResponseTemplate::new(503)).await;
    let (accounts, store, id) = service.accounts(Some(7200)).await;
    assert_eq!(accounts.sign_out(&id).await, Ok(Revoked::Failed));
    assert!(store.only().is_none());
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::SignInAgain);
}

#[tokio::test]
async fn a_store_that_does_not_delete_is_told_and_nothing_stays_in_memory() {
    let service = Service::gitlab().await;
    service.on("POST", "/oauth/revoke", ok(&json!({}))).await;
    let (accounts, store, id) = service.accounts(Some(7200)).await;
    store.fail(Some(SecretStoreError::Denied));
    assert_eq!(accounts.sign_out(&id).await, Err(AuthError::StoreDenied));
    assert_eq!(service.forms("/oauth/revoke").await.len(), 2, "taken back all the same");
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::SignInAgain);
}

#[tokio::test]
async fn the_account_is_asked_for_anew() {
    let service = Service::gitlab().await;
    let (accounts, _, id) = service.accounts(Some(7200)).await;
    service.once("GET", "/api/v4/user", ResponseTemplate::new(401)).await;
    service.once("POST", service.token_path(), ok(&tokens("second", Some(7200)))).await;
    assert_eq!(accounts.who(&id).await.unwrap().name, "Alex Moreau");
    let asked = service.asked("/api/v4/user").await;
    assert_eq!(asked.last().unwrap().headers["authorization"], "Bearer second-access");

    service.once("GET", "/api/v4/user", ok(&json!({ "id": 8, "username": "somebody" }))).await;
    assert!(matches!(accounts.who(&id).await, Err(AuthError::Unexpected(_))));
}

#[tokio::test]
async fn without_a_connection_a_good_token_is_still_given() {
    let service = Service::gitlab().await;
    let (_, store, id) = service.accounts(Some(7200)).await;
    let web = Web::stand_in([service.server.clone()], "http://127.0.0.1:9", Duration::from_millis(1)).unwrap();
    let accounts = Accounts::new(web, store.clone());
    let pass = git(&accounts, &id).await.unwrap();
    assert_eq!(pass.token().expose(), "first-access");
    accounts.refused(&id, &pass).await;
    assert_eq!(git(&accounts, &id).await.unwrap_err(), AuthError::Offline);
}
