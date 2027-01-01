//! What goes wrong beside the user: a server that refuses the sign-in git brought, and the trouble that is only told ([`Event::Background`]).
//!
//! The server speaks https with a certificate of its own, as no other one is given a sign-in. The helper is a program of another crate, which
//! `cargo test --workspace` builds beside these tests.

#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    env, fs,
    path::{Path, PathBuf},
    sync::{Arc, Mutex},
};

use asya_for_git_core::{Command, Event, Repo};
use asya_for_git_model::{Account, AccountId, FailureKind, Host, RemoteAddress, RemoteName, RepositoryId, ServiceKind};
use asya_for_git_system::secrets::SecretStore as _;
use base64::{Engine as _, engine::general_purpose::STANDARD};
use common::{Setting, Yard, commit, done, run, yard, yard_of};
use serde_json::json;
use tokio::{
    io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
    net::{TcpListener, TcpStream},
};
use tokio_rustls::{TlsAcceptor, rustls};

/// Nobody gave it out.
const TOKEN: &str = "made-up-access";

/// `target/debug/asya-for-git-helper`; the tests themselves lie in `target/debug/deps`.
fn helper() -> PathBuf {
    let this = env::current_exe().unwrap();
    let found = this.ancestors().skip(1).map(|folder| folder.join("asya-for-git-helper")).find(|helper| helper.is_file());
    found.unwrap_or_else(|| panic!("the helper is not built near {}: run `cargo test --workspace`", this.display()))
}

/// A server that refuses everybody. It notes the sign-ins it was shown.
async fn refusing(certificate: &Path) -> (String, Arc<Mutex<Vec<String>>>) {
    let own = rcgen::generate_simple_self_signed(["127.0.0.1".to_owned()]).unwrap();
    // `git` reads it as PEM: base64 in short lines.
    let text = STANDARD.encode(own.cert.der());
    let lines: Vec<_> = text.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect();
    fs::write(certificate, format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n"))).unwrap();
    let settings = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
        .with_safe_default_protocol_versions()
        .unwrap()
        .with_no_client_auth()
        .with_single_cert(vec![own.cert.der().clone()], own.signing_key.into())
        .unwrap();
    let acceptor = TlsAcceptor::from(Arc::new(settings));
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let host = listener.local_addr().unwrap().to_string();
    let shown = Arc::<Mutex<Vec<String>>>::default();
    let noted = Arc::clone(&shown);
    tokio::spawn(async move {
        while let Ok((stream, _)) = listener.accept().await {
            tokio::spawn(refuse(acceptor.clone(), stream, Arc::clone(&noted)));
        }
    });
    (host, shown)
}

/// One request, and then the connection is closed.
async fn refuse(acceptor: TlsAcceptor, stream: TcpStream, shown: Arc<Mutex<Vec<String>>>) {
    let Ok(stream) = acceptor.accept(stream).await else { return };
    let mut stream = BufReader::new(stream);
    loop {
        let mut line = String::new();
        if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
            return;
        }
        if line.trim_end().is_empty() {
            break;
        }
        if let Some((name, value)) = line.trim_end().split_once(": ")
            && name.eq_ignore_ascii_case("authorization")
        {
            shown.lock().unwrap().push(value.to_owned());
        }
    }
    let answer = "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
    let _ = stream.write_all(answer.as_bytes()).await;
    let _ = stream.shutdown().await;
}

/// Somebody is signed in at a GitLab of their own, with a token that can't be renewed.
async fn sign_in(yard: &Yard, host: &str) -> AccountId {
    let id = AccountId { service: ServiceKind::GitLab, host: Host::parse(host).unwrap(), user: "7".into() };
    let secret = json!({
        "version": 1, "login": "mara", "access": TOKEN, "refresh": null, "ends": null, "life": null,
        "client": "made-up-client-id", "client_secret": null, "redirect": null
    });
    yard.secrets.write(&format!("gitlab:{host}:7"), "a test", &secret.to_string().into()).await.unwrap();
    let account = Account { id: id.clone(), login: "mara".into(), name: "Mara".into(), emails: Vec::new(), avatar: None };
    yard.store.change_state(|state| state.put_account(account));
    id
}

async fn with_remote(yard: &Yard, address: &str) -> (PathBuf, Repo) {
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    done(&repo, Command::AddRemote(RemoteName::origin(), RemoteAddress::parse(address).unwrap())).await;
    (root, repo)
}

/// What was told in the background about this repository, or about none.
fn background(yard: &Yard, of: Option<RepositoryId>) -> Vec<FailureKind> {
    let events = yard.events.lock().unwrap();
    let told = |event: &Event| match event {
        Event::Background(id, failure) if *id == of => Some(failure.kind.clone()),
        _ => None,
    };
    events.iter().filter_map(told).collect()
}

/// Git got the token and the server says no at the very end. The push fails as a missing sign-in, the next one does not show the same token again but asks for
/// a new sign-in, and the commit is where it was.
#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_the_server_refuses_is_not_shown_twice() {
    // The certificate has to be known before the yard, whose folder is made with it.
    let place = tempfile::tempdir().unwrap();
    let certificate = place.path().join("certificate.pem");
    let (host, shown) = refusing(&certificate).await;
    let of_the_user = vec![
        ("GIT_SSL_CAINFO".to_owned(), Some(certificate.into_os_string())),
        ("GIT_SSL_NO_VERIFY".to_owned(), None),
        ("NO_PROXY".to_owned(), Some("127.0.0.1".into())),
    ];
    let yard = yard_of(&Setting { service: "http://127.0.0.1:9", has_trash: true, helper: Some(helper()), of_the_user });
    let account = sign_in(&yard, &host).await;
    let (root, repo) = with_remote(&yard, &format!("https://{host}/harbour/lamp.git")).await;
    fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("second")).await;

    let publish = || Command::Publish(RemoteName::origin(), common::branch("main"));
    let failure = run(&repo, publish()).await.unwrap_err();
    assert_eq!(failure.kind, FailureKind::SignIn(host.clone()), "{failure:?}");
    assert!(!format!("{failure:?}").contains(TOKEN));
    let first = shown.lock().unwrap().len();
    assert!(first > 0, "the server never saw the sign-in, so this shows nothing");

    let failure = run(&repo, publish()).await.unwrap_err();
    assert!(matches!(failure.kind, FailureKind::SignIn(_)), "{failure:?}");
    assert_eq!(shown.lock().unwrap().len(), first, "the same token again");
    yard.until(|| yard.heard(&Event::SignInAgain(account.clone()))).await;
    assert_eq!(yard.git(&root, &["log", "--format=%s"]), "second\nfirst");
    assert!(!format!("{:?}", yard.events.lock().unwrap()).contains(TOKEN));
}

/// Git can't be told to ask us for such a server alone. The user hears of it, and git goes on with their own setup.
#[tokio::test(flavor = "multi_thread")]
async fn a_server_that_git_cannot_be_told_of_is_told_in_the_background() {
    let yard = yard_of(&Setting { service: "http://127.0.0.1:9", has_trash: true, helper: Some(helper()), of_the_user: Vec::new() });
    // Nobody listens there, and no name is looked up.
    yard.configure("[http]\n\tproxy = http://127.0.0.1:9\n");
    sign_in(&yard, "my_host/lab").await;
    let (_, repo) = with_remote(&yard, "https://my_host/lab/harbour/lamp.git").await;
    assert!(run(&repo, Command::Fetch(None)).await.is_err());
    yard.until(|| !background(&yard, Some(repo.id())).is_empty()).await;
}

/// A damaged index, as after a crash of another program. It is told and not taken for an empty repository, and all is well once it is whole again.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_that_cannot_be_read_is_told_in_the_background() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    let index = root.join(".git/index");
    let whole = fs::read(&index).unwrap();
    fs::write(&index, "no index").unwrap();
    yard.until(|| !background(&yard, Some(repo.id())).is_empty()).await;
    assert!(!yard.heard(&Event::Gone(repo.id())));
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one\n");
    fs::write(&index, whole).unwrap();
    fs::write(root.join("a"), "two\n").unwrap();
    yard.until(|| repo.status().is_some_and(|status| status.changes.len() == 1)).await;
}
