//! The real services, with test accounts only and a person at the browser:
//!
//! `ASYA_GIT_LIVE=1 cargo test -p asya-for-git-auth --test live -- --ignored --nocapture --test-threads 1`
//!
//! Own servers: `ASYA_GIT_LIVE_SERVER` is the address, `ASYA_GIT_LIVE_CLIENT` the application's id and, for Data Center,
//! `ASYA_GIT_LIVE_CLIENT_SECRET` the application's secret. The address to register there is shown first. Each test signs out at its end, so nothing stays at the service.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::{env, sync::Arc};

use asya_for_git_auth::{Accounts, AuthError, Client, Revoked, Server, SignIn, Web, callback_address};
use asya_for_git_model::{Host, ServiceKind};
use common::Store;
use url::Url;

fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// Signs in, asks who it is, renews, asks again, signs out, and sees that the token is dead where the service can do that.
async fn all_of_it(server: Server, client: Client) {
    assert_eq!(var("ASYA_GIT_LIVE"), "1");
    let web = Web::new().unwrap();
    let sign_in = SignIn::start(&web, &server, &client).await.unwrap();
    eprintln!("Open {}", sign_in.address());
    if let Some(code) = sign_in.code() {
        eprintln!("and confirm {} at {}", code.text, code.server);
    }
    let signed_in = sign_in.finish().await.unwrap();
    let account = signed_in.account().clone();
    assert!(!account.login.is_empty() && !account.id.user.is_empty());

    let store = Arc::new(Store::default());
    let accounts = Accounts::new(web.clone(), store.clone());
    accounts.add(signed_in).await.unwrap();
    assert_eq!(accounts.who(&account.id).await.unwrap(), account);

    let api = Url::parse(&format!("{}/", accounts.api(&account.id))).unwrap();
    let old = accounts.for_api(&account.id, &api).await.unwrap();
    if store.only().unwrap().1["refresh"].is_string() {
        accounts.refused(&account.id, &old).await;
        let new = accounts.for_api(&account.id, &api).await.unwrap();
        assert_ne!(old.token().expose(), new.token().expose());
        assert_eq!(accounts.who(&account.id).await.unwrap(), account);
    }

    let (key, kept) = store.only().unwrap();
    let revoked = accounts.sign_out(&account.id).await.unwrap();
    assert_ne!(revoked, Revoked::Failed);
    if revoked == Revoked::Yes {
        store.put(&key, &kept.to_string());
        let error = Accounts::new(web, store).who(&account.id).await.unwrap_err();
        assert_eq!(error, AuthError::SignInAgain);
    }
}

async fn public(kind: ServiceKind) {
    let server = Server::public(kind).unwrap();
    let client = Client::built_in(&server).unwrap();
    all_of_it(server, client).await;
}

async fn own(kind: ServiceKind) {
    let server = Server::own(kind, Host::parse(&var("ASYA_GIT_LIVE_SERVER")).unwrap()).unwrap();
    eprintln!("The address to register there is {}", callback_address(&server));
    let mut client = Client::new(&var("ASYA_GIT_LIVE_CLIENT")).unwrap();
    if server.needs_client_secret() {
        client = client.with_secret(&var("ASYA_GIT_LIVE_CLIENT_SECRET").into()).unwrap();
    }
    all_of_it(server, client).await;
}

#[tokio::test]
#[ignore = "needs a test account at github.com and a person"]
async fn github() {
    public(ServiceKind::GitHub).await;
}

#[tokio::test]
#[ignore = "needs a test account at gitlab.com and a person"]
async fn gitlab() {
    public(ServiceKind::GitLab).await;
}

#[tokio::test]
#[ignore = "needs a test account at bitbucket.org and a person"]
async fn bitbucket() {
    public(ServiceKind::Bitbucket).await;
}

#[tokio::test]
#[ignore = "needs a GitHub Enterprise Server and a person"]
async fn github_enterprise_server() {
    own(ServiceKind::GitHub).await;
}

#[tokio::test]
#[ignore = "needs a GitLab server and a person"]
async fn gitlab_server() {
    own(ServiceKind::GitLab).await;
}

#[tokio::test]
#[ignore = "needs a Bitbucket Data Center and a person"]
async fn bitbucket_data_center() {
    own(ServiceKind::BitbucketDataCenter).await;
}
