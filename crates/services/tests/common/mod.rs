//! What the tests share: a stand-in for a service with somebody signed in there.
//!
//! The answers in these tests are built from the samples and descriptions in each service's documentation, with made-up values. They are **not
//! recorded**: recordings come with the test accounts (`live.rs`).

#![allow(dead_code, reason = "each file of tests uses another part")]

use std::{
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use asya_for_git_auth::{Accounts, Server, Web};
use asya_for_git_model::{
    Account, AccountId, BranchName, Check, CheckState, Failure, Host, ObjectId, RemoteAddress, RemoteRepository, ServiceKind, Visibility,
};
use asya_for_git_services::{Network, Service, connect};
use asya_for_git_system::secrets::{MemoryStore, SecretStore as _};
use serde_json::{Value, json};
use wiremock::{
    Mock, MockServer, Request, ResponseTemplate,
    matchers::{any, method, path},
};

/// The token everybody here is signed in with.
pub(crate) const TOKEN: &str = "first-access";
/// A second lasts this long.
pub(crate) const SECOND: Duration = Duration::from_millis(5);
pub(crate) const SHA: &str = "6dcb09b5b57875f334f61aebed695e2e4193db5e";
pub(crate) const OTHER_SHA: &str = "a3c4e02c9a3755eccdc3764e6ea13facdf30f923";

/// A service with somebody signed in.
pub(crate) struct Stage {
    pub(crate) mock: MockServer,
    pub(crate) network: Network,
    pub(crate) service: Arc<dyn Service>,
    pub(crate) kind: ServiceKind,
}

pub(crate) fn server(kind: ServiceKind) -> Server {
    match kind {
        ServiceKind::BitbucketDataCenter => Server::own(kind, Host::parse("git.example").unwrap()).unwrap(),
        _ => Server::public(kind).unwrap(),
    }
}

/// Signs somebody in at a server for which `address` stands in.
pub(crate) async fn signed_in(server: Server, address: &str, refresh: Option<&str>) -> Arc<dyn Service> {
    signed_in_with(&Network::stand_in(address, SECOND).unwrap(), server, address, refresh).await
}

async fn signed_in_with(network: &Network, server: Server, address: &str, refresh: Option<&str>) -> Arc<dyn Service> {
    let kind = server.kind();
    let host = server.host().clone();
    let user = if kind == ServiceKind::Bitbucket { "{00000000-0000-0000-0000-000000000007}" } else { "7" };
    let account = Account {
        id: AccountId { service: kind, host: host.clone(), user: user.to_owned() },
        login: "alexmoreau".to_owned(),
        name: "Alex Moreau".to_owned(),
        emails: Vec::new(),
        avatar: None,
    };
    let name = match kind {
        ServiceKind::GitHub => "github",
        ServiceKind::GitLab => "gitlab",
        ServiceKind::Bitbucket => "bitbucket",
        ServiceKind::BitbucketDataCenter => "bitbucket-data-center",
    };
    let wants_secret = refresh.is_some() && matches!(kind, ServiceKind::Bitbucket | ServiceKind::BitbucketDataCenter);
    let secret = json!({
        "version": 1, "login": "alexmoreau", "access": TOKEN, "refresh": refresh,
        "ends": refresh.map(|_| 4_102_444_800_u64), "life": refresh.map(|_| 7200),
        "client": "made-up-client-id", "client_secret": wants_secret.then_some("made-up-client-secret"), "redirect": null
    });
    let store = Arc::new(MemoryStore::new());
    store.write(&format!("{name}:{}:{user}", host.as_str()), "a test", &secret.to_string().into()).await.unwrap();
    let web = Web::stand_in([server], address, SECOND).unwrap();
    let accounts = Arc::new(Accounts::new(web, store));
    connect(network, &accounts, &account).unwrap()
}

impl Stage {
    pub(crate) async fn at(server: Server) -> Self {
        let mock = MockServer::start().await;
        let kind = server.kind();
        let network = Network::stand_in(&mock.uri(), SECOND).unwrap();
        let service = signed_in_with(&network, server, &mock.uri(), None).await;
        Self { mock, network, service, kind }
    }

    pub(crate) async fn of(kind: ServiceKind) -> Self {
        Self::at(server(kind)).await
    }

    /// Where the API begins at the stand-in.
    pub(crate) fn api(&self) -> &'static str {
        match self.kind {
            ServiceKind::GitHub => "/api-host",
            ServiceKind::GitLab => "/api/v4",
            ServiceKind::Bitbucket => "/api-host/2.0",
            ServiceKind::BitbucketDataCenter => "/rest",
        }
    }

    pub(crate) async fn on(&self, verb: &str, at: &str, answer: ResponseTemplate) {
        Mock::given(method(verb)).and(path(format!("{}{at}", self.api()))).respond_with(answer).mount(&self.mock).await;
    }

    pub(crate) async fn get(&self, at: &str, answer: Value) {
        self.on("GET", at, ok(&answer)).await;
    }

    /// Answers the next time with this. The first one given is the first one used.
    pub(crate) async fn once(&self, verb: &str, at: &str, answer: ResponseTemplate) {
        let mock = Mock::given(method(verb)).and(path(format!("{}{at}", self.api()))).respond_with(answer);
        mock.up_to_n_times(1).with_priority(1).mount(&self.mock).await;
    }

    /// Whatever has no answer yet gets this one.
    pub(crate) async fn always(&self, answer: ResponseTemplate) {
        Mock::given(any()).respond_with(answer).with_priority(200).mount(&self.mock).await;
    }

    pub(crate) async fn asked(&self) -> Vec<Request> {
        self.mock.received_requests().await.unwrap()
    }

    /// The questions at an address, as names and values.
    pub(crate) async fn queries(&self, at: &str) -> Vec<Vec<(String, String)>> {
        let at = format!("{}{at}", self.api());
        self.asked().await.iter().filter(|it| it.url.path() == at).map(|it| it.url.query_pairs().into_owned().collect()).collect()
    }

    /// The bodies sent to an address.
    pub(crate) async fn bodies(&self, at: &str) -> Vec<Value> {
        let at = format!("{}{at}", self.api());
        self.asked().await.iter().filter(|it| it.url.path() == at && !it.body.is_empty()).map(|it| it.body_json().unwrap()).collect()
    }
}

pub(crate) fn ok(answer: &Value) -> ResponseTemplate {
    ResponseTemplate::new(200).set_body_json(answer)
}

pub(crate) fn status(status: u16, answer: &Value) -> ResponseTemplate {
    ResponseTemplate::new(status).set_body_json(answer)
}

pub(crate) fn has(query: &[(String, String)], name: &str, value: &str) -> bool {
    query.iter().any(|(key, given)| key == name && given == value)
}

pub(crate) fn branch(name: &str) -> BranchName {
    BranchName::new(name).unwrap()
}

pub(crate) fn commit() -> ObjectId {
    ObjectId::parse(SHA).unwrap()
}

pub(crate) fn address(text: &str) -> RemoteAddress {
    RemoteAddress::parse(text).unwrap()
}

pub(crate) fn at(seconds: u64) -> SystemTime {
    UNIX_EPOCH + Duration::from_secs(seconds)
}

/// A repository of this service, as an earlier answer gave it.
pub(crate) fn repository(kind: ServiceKind) -> RemoteRepository {
    let (key, https) = match kind {
        ServiceKind::GitHub => ("harbour-team/lighthouse", "https://github.com/harbour-team/lighthouse.git"),
        ServiceKind::GitLab => ("harbour-team/coast/lighthouse", "https://gitlab.com/harbour-team/coast/lighthouse.git"),
        ServiceKind::Bitbucket => ("harbour-team/lighthouse", "https://bitbucket.org/harbour-team/lighthouse.git"),
        ServiceKind::BitbucketDataCenter => ("PRJ/lighthouse", "https://git.example/scm/prj/lighthouse.git"),
    };
    let (owner, name) = key.rsplit_once('/').unwrap();
    RemoteRepository {
        key: key.to_owned(),
        owner: owner.to_owned(),
        name: name.to_owned(),
        description: String::new(),
        visibility: Visibility::Private,
        default_branch: Some(branch("main")),
        is_empty: Some(false),
        https: address(https),
        ssh: None,
        page: String::new(),
        parent: None,
        can_push: Some(true),
        archived: false,
    }
}

pub(crate) fn check(key: &str) -> Check {
    Check {
        key: key.to_owned(),
        name: "build".to_owned(),
        group: None,
        state: CheckState::Failed,
        summary: String::new(),
        seconds: None,
        page: None,
        steps: Vec::new(),
        can_run_again: true,
    }
}

/// The repositories of all pages, and how many pages there were.
pub(crate) async fn all_repositories(service: &dyn Service) -> Result<(Vec<RemoteRepository>, usize), Failure> {
    let (mut all, mut count, mut after) = (Vec::new(), 0, None);
    loop {
        let page = service.repositories(after.as_ref()).await?;
        all.extend(page.items);
        count += 1;
        assert!(count < 20, "the list has no end");
        after = page.next;
        if after.is_none() {
            return Ok((all, count));
        }
    }
}
