//! What the tests share: a stand-in for a service, answering in the words of its documentation with made-up values; a browser that follows the
//! way back; and a credential store that can fail.

#![allow(dead_code, reason = "each file of tests uses another part")]

use std::{
    collections::HashMap,
    pin::Pin,
    sync::{Arc, Mutex},
    time::Duration,
};

use asya_for_git_auth::{Accounts, AuthError, Client, Kept, Server, SignIn, SignedIn, Web};
use asya_for_git_model::{AccountId, Host, ServiceKind};
use asya_for_git_system::secrets::{SecretStore, SecretStoreError};
use secrecy::{ExposeSecret as _, SecretString};
use serde_json::{Value, json};
use url::Url;
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{method, path},
};

pub(crate) const CLIENT: &str = "made-up-client-id";
pub(crate) const CLIENT_SECRET: &str = "made-up-client-secret";

/// A stand-in for one server.
pub(crate) struct Service {
    pub(crate) mock: MockServer,
    pub(crate) server: Server,
    pub(crate) web: Web,
}

impl Service {
    pub(crate) async fn start(server: Server) -> Self {
        let mock = MockServer::start().await;
        let web = Web::stand_in([server.clone()], &mock.uri(), Duration::from_millis(10)).unwrap();
        Self { mock, server, web }
    }

    pub(crate) async fn github() -> Self {
        Self::start(Server::public(ServiceKind::GitHub).unwrap()).await
    }

    pub(crate) async fn gitlab() -> Self {
        Self::start(Server::public(ServiceKind::GitLab).unwrap()).await
    }

    pub(crate) async fn own_gitlab() -> Self {
        Self::start(Server::own(ServiceKind::GitLab, Host::parse("git.example:8443").unwrap()).unwrap()).await
    }

    pub(crate) async fn bitbucket() -> Self {
        Self::start(Server::public(ServiceKind::Bitbucket).unwrap()).await
    }

    pub(crate) async fn data_center() -> Self {
        Self::start(Server::own(ServiceKind::BitbucketDataCenter, Host::parse("git.example").unwrap()).unwrap()).await
    }

    pub(crate) fn client(&self) -> Client {
        let client = Client::new(CLIENT).unwrap();
        if self.server.needs_client_secret() { client.with_secret(&SecretString::from(CLIENT_SECRET)).unwrap() } else { client }
    }

    /// Answers with this, always.
    pub(crate) async fn on(&self, verb: &str, at: &str, answer: ResponseTemplate) {
        Mock::given(method(verb)).and(path(at)).respond_with(answer).mount(&self.mock).await;
    }

    /// Answers the next time with this. The first one given is the first one used.
    pub(crate) async fn once(&self, verb: &str, at: &str, answer: ResponseTemplate) {
        Mock::given(method(verb)).and(path(at)).respond_with(answer).up_to_n_times(1).with_priority(1).mount(&self.mock).await;
    }

    pub(crate) fn token_path(&self) -> &'static str {
        match self.server.kind() {
            ServiceKind::GitHub => "/login/oauth/access_token",
            ServiceKind::GitLab => "/oauth/token",
            ServiceKind::Bitbucket => "/site/oauth2/access_token",
            ServiceKind::BitbucketDataCenter => "/rest/oauth2/latest/token",
        }
    }

    /// What was asked at a path, as forms.
    pub(crate) async fn forms(&self, at: &str) -> Vec<HashMap<String, String>> {
        self.asked(at).await.iter().map(form).collect()
    }

    pub(crate) async fn asked(&self, at: &str) -> Vec<Request> {
        self.mock.received_requests().await.unwrap().into_iter().filter(|request| request.url.path() == at).collect()
    }

    /// The tokens GitLab was asked to take back, in the order they came.
    pub(crate) async fn taken_back(&self) -> Vec<String> {
        self.forms("/oauth/revoke").await.into_iter().map(|mut form| form.remove("token").unwrap()).collect()
    }

    /// Tells who the user is, as each service does.
    pub(crate) async fn knows_the_user(&self) {
        match self.server.kind() {
            ServiceKind::GitHub => {
                self.on("GET", "/api-host/user", ok(&github_user())).await;
                self.on(
                    "GET",
                    "/api-host/user/emails",
                    ok(&json!([
                        { "email": "alex@site.example", "verified": true, "primary": true, "visibility": "private" },
                        { "email": "7+alexmoreau@users.noreply.github.com", "verified": true, "primary": false, "visibility": null },
                        { "email": "old@site.example", "verified": false, "primary": false, "visibility": null }
                    ])),
                )
                .await;
            }
            ServiceKind::GitLab => {
                self.on(
                    "GET",
                    "/api/v4/user",
                    ok(&json!({
                        "id": 7, "username": "alexmoreau", "name": "Alex Moreau", "state": "active", "locked": false,
                        "avatar_url": "https://gitlab.com/uploads/-/system/user/avatar/7/avatar.png",
                        "web_url": "https://gitlab.com/alexmoreau", "email": "alex@site.example", "public_email": "",
                        "commit_email": "7-alexmoreau@users.noreply.gitlab.com", "location": null
                    })),
                )
                .await;
            }
            ServiceKind::Bitbucket => {
                self.on(
                    "GET",
                    "/api-host/2.0/user",
                    ok(&json!({
                        "type": "user", "uuid": "{00000000-0000-0000-0000-000000000007}", "display_name": "Alex Moreau",
                        "nickname": "alexmoreau", "account_id": "000000:0", "created_on": "2020-01-01T00:00:00+00:00",
                        "links": { "avatar": { "href": "https://secure.gravatar.com/avatar/00" } }
                    })),
                )
                .await;
                self.on(
                    "GET",
                    "/api-host/2.0/user/emails",
                    ok(&json!({ "values": [
                        { "type": "email", "email": "other@site.example", "is_primary": false, "is_confirmed": true },
                        { "type": "email", "email": "alex@site.example", "is_primary": true, "is_confirmed": true },
                        { "type": "email", "email": "new@site.example", "is_primary": false, "is_confirmed": false }
                    ], "pagelen": 100, "size": 3, "page": 1 })),
                )
                .await;
            }
            ServiceKind::BitbucketDataCenter => {
                self.on(
                    "GET",
                    "/rest/api/latest/users",
                    ok(&json!({ "size": 2, "limit": 100, "isLastPage": true, "start": 0, "values": [
                        { "name": "alexmoreau2", "emailAddress": "two@site.example", "active": true, "displayName": "Alex Moreau",
                          "id": 102, "slug": "alexmoreau2", "type": "NORMAL" },
                        { "name": "AlexMoreau", "emailAddress": "alex@site.example", "active": true, "displayName": "Alex Moreau",
                          "id": 7, "slug": "alexmoreau", "type": "NORMAL" }
                    ] }))
                    .insert_header("X-AUSERNAME", "alexmoreau"),
                )
                .await;
            }
        }
    }

    /// Signs the user in with the first tokens of [`tokens`], in whichever way the service has.
    pub(crate) async fn signed_in(&self, expires_in: Option<u64>) -> SignedIn {
        self.knows_the_user().await;
        self.once("POST", self.token_path(), ok(&tokens("first", expires_in))).await;
        if self.server.kind() == ServiceKind::GitHub {
            self.on("POST", "/login/device/code", ok(&self.device_code(1))).await;
        }
        let sign_in = SignIn::start(&self.web, &self.server, &self.client()).await.unwrap();
        if self.server.kind() != ServiceKind::GitHub {
            allow(sign_in.address()).await;
        }
        sign_in.finish().await.unwrap()
    }

    /// Accounts with that user in them, and the store behind them.
    pub(crate) async fn accounts(&self, expires_in: Option<u64>) -> (Accounts, Arc<Store>, AccountId) {
        let store = Arc::new(Store::default());
        let accounts = Accounts::new(self.web.clone(), store.clone());
        let signed_in = self.signed_in(expires_in).await;
        let id = signed_in.account().id.clone();
        assert_eq!(accounts.add(signed_in).await, Ok(Kept::InStore));
        (accounts, store, id)
    }

    pub(crate) fn device_code(&self, interval: u64) -> Value {
        json!({
            "device_code": "made-up-device-code", "user_code": "WDJB-MJHT", "verification_uri": format!("{}/login/device", self.mock.uri()),
            "expires_in": 900, "interval": interval
        })
    }
}

pub(crate) fn github_user() -> Value {
    json!({
        "login": "alexmoreau", "id": 7, "node_id": "x", "avatar_url": "https://avatars.githubusercontent.com/u/7?v=4", "type": "User",
        "name": "Alex Moreau", "email": null, "two_factor_authentication": true
    })
}

/// Tokens in the form all of them share: `first-access`, `first-refresh`.
pub(crate) fn tokens(which: &str, expires_in: Option<u64>) -> Value {
    let mut told = json!({ "access_token": format!("{which}-access"), "token_type": "bearer" });
    if let Some(seconds) = expires_in {
        told["expires_in"] = json!(seconds);
        told["refresh_token"] = json!(format!("{which}-refresh"));
    }
    told
}

pub(crate) fn ok(body: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(body)
}

pub(crate) fn refusal(status: u16, word: &str) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(json!({ "error": word, "error_description": "Words for people." }))
}

pub(crate) fn form(request: &Request) -> HashMap<String, String> {
    let mut fields = HashMap::new();
    for (name, value) in url::form_urlencoded::parse(&request.body) {
        assert!(fields.insert(name.to_string(), value.to_string()).is_none(), "{name} is there twice");
    }
    fields
}

pub(crate) fn query(address: &Url) -> HashMap<String, String> {
    address.query_pairs().map(|(name, value)| (name.into_owned(), value.into_owned())).collect()
}

/// The browser comes back with these fields. Gives the page it sees.
pub(crate) async fn come_back(address: &Url, fields: &[(&str, &str)]) -> (u16, String) {
    let mut back = Url::parse(&query(address)["redirect_uri"]).unwrap();
    assert_eq!(back.host_str(), Some("127.0.0.1"));
    back.query_pairs_mut().extend_pairs(fields);
    let browser = reqwest::Client::builder().no_proxy().timeout(Duration::from_secs(10)).build().unwrap();
    let page = browser.get(back).send().await.unwrap();
    (page.status().as_u16(), page.text().await.unwrap())
}

/// Waits until this is so, for what goes on beside the test.
pub(crate) async fn until(mut is_so: impl AsyncFnMut() -> bool) {
    let waiting = async {
        while !is_so().await {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    };
    tokio::time::timeout(Duration::from_secs(10), waiting).await.expect("it never came to be");
}

/// The user allows it: the browser comes back with a code.
pub(crate) async fn allow(address: &Url) -> (u16, String) {
    let state = query(address)["state"].clone();
    come_back(address, &[("code", "made-up-code"), ("state", &state)]).await
}

/// A credential store in memory that fails when it is told to.
#[derive(Default)]
pub(crate) struct Store {
    kept: Mutex<HashMap<String, String>>,
    fails: Mutex<Option<SecretStoreError>>,
    writes: Mutex<usize>,
}

type Work<'a, T> = Pin<Box<dyn Future<Output = Result<T, SecretStoreError>> + Send + 'a>>;

impl Store {
    pub(crate) fn fail(&self, error: Option<SecretStoreError>) {
        *self.fails.lock().unwrap() = error;
    }

    /// How often something was to be written, failures included.
    pub(crate) fn writes(&self) -> usize {
        *self.writes.lock().unwrap()
    }

    /// The only thing in it.
    pub(crate) fn only(&self) -> Option<(String, Value)> {
        let kept = self.kept.lock().unwrap();
        assert!(kept.len() < 2);
        kept.iter().next().map(|(key, text)| (key.clone(), serde_json::from_str(text).unwrap()))
    }

    pub(crate) fn put(&self, key: &str, text: &str) {
        self.kept.lock().unwrap().insert(key.to_owned(), text.to_owned());
    }

    fn check(&self) -> Result<(), SecretStoreError> {
        self.fails.lock().unwrap().clone().map_or(Ok(()), Err)
    }
}

impl SecretStore for Store {
    fn read<'a>(&'a self, key: &'a str) -> Work<'a, Option<SecretString>> {
        Box::pin(async move {
            self.check()?;
            Ok(self.kept.lock().unwrap().get(key).map(|text| SecretString::from(text.as_str())))
        })
    }

    fn write<'a>(&'a self, key: &'a str, label: &'a str, value: &'a SecretString) -> Work<'a, ()> {
        Box::pin(async move {
            *self.writes.lock().unwrap() += 1;
            self.check()?;
            assert!(!value.expose_secret().is_empty() && label.starts_with("Asya for Git: ") && !label.contains("access"));
            self.put(key, value.expose_secret());
            Ok(())
        })
    }

    fn delete<'a>(&'a self, key: &'a str) -> Work<'a, ()> {
        Box::pin(async move {
            self.check()?;
            self.kept.lock().unwrap().remove(key);
            Ok(())
        })
    }
}

/// Why a sign-in didn't come to be.
pub(crate) async fn why(sign_in: SignIn) -> AuthError {
    sign_in.finish().await.unwrap_err()
}
