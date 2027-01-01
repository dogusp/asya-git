//! The real services, with test accounts only and a person at the browser:
//!
//! `ASYA_GIT_LIVE=1 cargo test -p asya-for-git-services --test live -- --ignored --nocapture --test-threads 1`
//!
//! Own servers: `ASYA_GIT_LIVE_SERVER`, `ASYA_GIT_LIVE_CLIENT` and `ASYA_GIT_LIVE_CLIENT_SECRET` as in the live tests of
//! `asya-for-git-auth`.
//!
//! Each test makes a private repository with a name of its own under the test account, puts a commit on two branches, asks everything the
//! interface has, and shows the pages it can't check itself: a person opens them. The app has no right to delete a repository, so the address
//! where that is done is shown at the end.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::{
    env,
    process::Command,
    sync::Arc,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use asya_for_git_auth::{Accounts, Client, Server, SignIn, Web};
use asya_for_git_model::{
    BranchName, Capability, FailureKind, Host, NewPullRequest, NewRepository, ObjectId, OwnerKind, ServiceKind, Visibility,
};
use asya_for_git_services::{Network, Place, Service, connect};
use asya_for_git_system::secrets::MemoryStore;

fn var(name: &str) -> String {
    env::var(name).unwrap_or_else(|_| panic!("{name} is not set"))
}

/// Runs git in a folder that knows nothing of the user's own setup. The sign-in goes through the environment, never through an argument.
fn git(folder: &std::path::Path, authorization: Option<&str>, arguments: &[&str]) -> String {
    let mut git = Command::new("git");
    git.current_dir(folder).args(arguments).env("GIT_CONFIG_GLOBAL", folder.join("none")).env("GIT_CONFIG_NOSYSTEM", "1");
    git.env("GIT_TERMINAL_PROMPT", "0").env("GIT_CONFIG_COUNT", "0");
    for (name, value) in [("NAME", "Alex Moreau"), ("EMAIL", "alex@site.example")] {
        git.env(format!("GIT_AUTHOR_{name}"), value).env(format!("GIT_COMMITTER_{name}"), value);
    }
    if let Some(authorization) = authorization {
        git.env("GIT_CONFIG_COUNT", "1").env("GIT_CONFIG_KEY_0", "http.extraHeader").env("GIT_CONFIG_VALUE_0", authorization);
    }
    let output = git.output().unwrap();
    // The words of git may have an address in them, but no sign-in: that is in no address.
    assert!(output.status.success(), "git {}: {}", arguments[0], String::from_utf8_lossy(&output.stderr));
    String::from_utf8(output.stdout).unwrap().trim().to_owned()
}

fn base64(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::new();
    for piece in bytes.chunks(3) {
        let bits = piece.iter().chain([0, 0].iter()).take(3).fold(0_usize, |bits, byte| (bits << 8) | usize::from(*byte));
        for place in 0..4 {
            out.push(if place <= piece.len() { char::from(DIGITS[(bits >> (18 - 6 * place)) & 63]) } else { '=' });
        }
    }
    out
}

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
    let accounts = Arc::new(Accounts::new(web, Arc::new(MemoryStore::new())));
    accounts.add(signed_in).await.unwrap();
    let service = connect(&Network::new().unwrap(), &accounts, &account).unwrap();

    let name = format!("asya-test-{}", SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs());
    let result = with_repository(&*service, &accounts, &name).await;
    accounts.sign_out(&account.id).await.unwrap();
    eprintln!("Delete the repository in its settings: {result}");
}

/// Gives the page of the repository it made.
async fn with_repository(service: &dyn Service, accounts: &Accounts, name: &str) -> String {
    let can = |capability| service.capabilities().has(capability);
    let owners = service.owners().await.unwrap();
    // Never an organisation as long as the account itself can have repositories.
    let own = owners.iter().find(|owner| owner.kind == OwnerKind::User);
    let owner = own.or(owners.first()).expect("the test account needs a place for repositories");
    let new = NewRepository {
        owner: owner.key.clone(),
        name: name.to_owned(),
        description: "Made by a test of Asya for Git".to_owned(),
        visibility: Visibility::Private,
    };
    let made = service.create(&new).await.unwrap();
    eprintln!("Made {}", made.page);
    assert_eq!((made.visibility, made.can_push, made.name.as_str()), (Visibility::Private, Some(true), name));
    assert_eq!(service.create(&new).await.unwrap_err().kind, FailureKind::Exists(name.to_owned()));
    let empty = service.repository(&made.https).await.unwrap();
    assert_eq!((empty.key.as_str(), &empty.default_branch, empty.can_push), (made.key.as_str(), &None, Some(true)));
    assert_eq!((made.is_empty, empty.is_empty), (Some(true), Some(true)));

    let folder = env::temp_dir().join(name);
    std::fs::create_dir(&folder).unwrap();
    let pass = accounts.for_git(service.account(), &made.https).await.unwrap();
    let authorization = format!("Authorization: Basic {}", base64(format!("{}:{}", pass.user(), pass.token().expose()).as_bytes()));
    git(&folder, None, &["init", "--quiet", "--initial-branch=main"]);
    git(&folder, None, &["commit", "--quiet", "--allow-empty", "--message=Light the lamp"]);
    // One commit more: no service opens a pull request without one.
    git(&folder, None, &["switch", "--quiet", "--create", "feat/faster#1"]);
    git(&folder, None, &["commit", "--quiet", "--allow-empty", "--message=Light it faster"]);
    let head = ObjectId::parse(&git(&folder, None, &["rev-parse", "HEAD"])).unwrap();
    git(&folder, Some(&authorization), &["push", "--quiet", &made.https.to_git(), "main", "feat/faster#1"]);
    std::fs::remove_dir_all(&folder).unwrap();

    let (main, faster) = (BranchName::new("main").unwrap(), BranchName::new("feat/faster#1").unwrap());
    let mut default = None;
    for _ in 0..10 {
        default = service.default_branch(&made).await.unwrap();
        if default.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
    assert_eq!(default, Some(main.clone()));
    assert_eq!(service.repository(&made.https).await.unwrap().is_empty, Some(false));

    let mut after = None;
    let mut is_listed = false;
    loop {
        let page = service.repositories(after.as_ref()).await.unwrap();
        is_listed |= page.items.iter().any(|it| it.key == made.key && it.can_push == Some(true));
        after = page.next;
        if after.is_none() {
            break;
        }
    }
    assert!(is_listed);
    assert!(service.pull_requests(&made, None, None).await.unwrap().items.is_empty());
    assert_eq!(service.pull_request(&made, 999_999).await.unwrap_err().kind, FailureKind::NotFound);
    let checks = service.checks(&made, &head).await.unwrap();
    assert!(checks.all.is_empty() && !checks.is_partial, "{checks:?}");
    assert!(!service.rules(&made, &faster).await.unwrap().needs_signature);
    assert!(service.issues(&made, "lamp").await.unwrap().is_empty());
    assert!(!can(Capability::Mentions) || !service.people(&made, "").await.unwrap().is_empty());
    if let Some(address) = service.author_picture(&made, &head).await.unwrap() {
        assert!(service.picture(&address).await.unwrap().kind.starts_with("image/"));
    }

    eprintln!("Open each of these and see that it is what it says:");
    for (what, place) in [
        ("the repository", Place::Repository),
        ("the branch feat/faster#1", Place::Branch(&faster)),
        ("the commit", Place::Commit(&head)),
        ("the comparison of both branches", Place::Comparison { into: &main, from: &faster }),
        ("a new issue", Place::NewIssue),
    ] {
        eprintln!("  {what}: {}", service.page(&made, place).as_deref().unwrap_or("there is none"));
    }
    eprintln!("  where access is taken back: {}", service.permissions_page());
    let new = NewPullRequest { into: main, from: faster.clone(), from_fork: None };
    eprintln!("  a new pull request, which you now open: {}", service.new_pull_request_page(&made, &new));
    let mut opened = None;
    // Ten minutes for the person.
    for _ in 0..60 {
        opened = service.pull_requests(&made, Some(&faster), None).await.unwrap().items.pop();
        if opened.is_some() {
            break;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    let opened = opened.expect("nobody opened the pull request");
    assert_eq!((&opened.from, &opened.head, opened.from_fork), (&faster, &head, false));
    assert_eq!(service.pull_request(&made, opened.number).await.unwrap().title, opened.title);
    assert!(service.source(&made, &opened).is_some());
    eprintln!("Write a comment at {} now", opened.page);
    for _ in 0..60 {
        if !service.talk(&made, opened.number, UNIX_EPOCH).await.unwrap().comments.is_empty() {
            return made.page;
        }
        tokio::time::sleep(Duration::from_secs(10)).await;
    }
    panic!("nobody wrote a comment, or it was not found");
}

async fn public(kind: ServiceKind) {
    let server = Server::public(kind).unwrap();
    let client = Client::built_in(&server).unwrap();
    all_of_it(server, client).await;
}

async fn own(kind: ServiceKind) {
    let server = Server::own(kind, Host::parse(&var("ASYA_GIT_LIVE_SERVER")).unwrap()).unwrap();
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
#[ignore = "needs an Enterprise Server and a person"]
async fn own_github() {
    own(ServiceKind::GitHub).await;
}

#[tokio::test]
#[ignore = "needs a GitLab server and a person"]
async fn own_gitlab() {
    own(ServiceKind::GitLab).await;
}

#[tokio::test]
#[ignore = "needs a Data Center server and a person"]
async fn data_center() {
    own(ServiceKind::BitbucketDataCenter).await;
}
