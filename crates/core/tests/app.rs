//! The app as a whole: the list, trust, folders that are gone, cloning, accounts.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, time::Duration};

use asya_for_git_core::{Arrival, ChangeFilter, Checkout, CloneRequest, Command, Event, Opening, OwnSettings, Revoked};
use asya_for_git_model::{Account, AccountId, FailureKind, Host, RemoteAddress, RemoteName, Revision, ServiceKind};
use asya_for_git_system::{secrets::SecretStore as _, single::Request};
use common::{Yard, branch, commit, done, path, patiently, run, yard, yard_with};
use serde_json::json;
use tokio_util::sync::CancellationToken;
use wiremock::{
    Mock, MockServer, ResponseTemplate,
    matchers::{method, path_regex},
};

#[tokio::test(flavor = "multi_thread")]
async fn nothing_of_a_strange_repository_starts_before_the_user_agrees() {
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    let trace = yard.path("trace");
    yard.git(&root, &["config", "core.fsmonitor", &format!("touch '{}'; false", trace.display())]);
    let id = yard.core.add(&root).await.unwrap();
    let Opening::Trust(question) = yard.core.open(id).await.unwrap() else { panic!("it has a program") };
    assert_eq!((question.repository, question.programs.len()), (id, 1));
    assert!(!trace.exists());
    yard.core.trust(&question);
    assert!(matches!(yard.core.open(id).await.unwrap(), Opening::Ready(_)));
    // Another program is another question.
    yard.git(&root, &["config", "core.fsmonitor", "false # other"]);
    assert!(matches!(yard.core.open(id).await.unwrap(), Opening::Trust(_)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_is_gone_is_marked_and_can_be_found_again() {
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    let id = yard.core.add(&root).await.unwrap();
    assert_eq!(yard.core.add(&root).await.unwrap(), id, "it is in the list once");
    patiently(|| fs::rename(&root, yard.path("moved")));
    let Err(failure) = yard.core.open(id).await else { panic!("it is gone") };
    assert!(matches!(failure.kind, FailureKind::RepositoryGone(_)));
    assert!(yard.core.repositories("")[0].rows[0].is_missing);
    yard.core.locate(id, &yard.path("moved")).await.unwrap();
    assert!(matches!(yard.core.open(id).await.unwrap(), Opening::Ready(_)));
    yard.core.rename(id, Some("Lighthouse"));
    assert_eq!(yard.core.repositories("light")[0].rows[0].name, "Lighthouse");
    yard.core.trash_folder(id).await.unwrap();
    assert!(!yard.path("moved").exists() && yard.core.repositories("").is_empty());
}

/// The folder of a worktree goes, and comes back empty: git finds the repository around it from there, which nobody opened.
#[tokio::test(flavor = "multi_thread")]
async fn a_worktree_that_is_gone_never_becomes_the_repository_around_it() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let id = yard.core.add(&root).await.unwrap();
    let main = yard.open(&root).await;
    let tree = root.join("trees/oar");
    let checkout = Checkout::New { name: branch("oar"), from: Revision::Head };
    done(&main, Command::AddWorktree(tree.clone(), checkout)).await;
    let Opening::Ready(repo) = yard.core.open_worktree(id, &tree).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!(repo.branch(), Some(branch("oar")));
    assert_eq!(main.branches("").await.unwrap_err().kind, FailureKind::Cancelled, "it was left");

    patiently(|| fs::remove_dir_all(&tree));
    fs::create_dir(&tree).unwrap();
    fs::write(root.join("a"), "two\n").unwrap();
    for failure in [run(&repo, commit("no")).await.unwrap_err(), repo.refresh().await.unwrap_err()] {
        assert!(matches!(failure.kind, FailureKind::RepositoryGone(_)), "{failure:?}");
    }
    assert_eq!(yard.git(&root, &["log", "--format=%s"]), "first");
    let Err(failure) = yard.core.open_worktree(id, &tree).await else { panic!("it is gone") };
    assert!(matches!(failure.kind, FailureKind::RepositoryGone(_)));
    // Opening the repository itself is another thing.
    let Opening::Ready(repo) = yard.core.open(id).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!((repo.folder(), repo.branch()), (root.clone(), Some(branch("main"))));
    assert!(yard.core.open_worktree(id, &tree).await.is_err());
    assert!(repo.branches("").await.is_ok(), "what is open stays open");
    assert_eq!(yard.store.state().repository(id).unwrap().last_worktree.as_deref(), Some(root.as_path()));
}

/// The folder of a worktree goes, and somebody puts another repository there. It is not this one under its name.
#[tokio::test(flavor = "multi_thread")]
async fn another_repository_in_the_folder_of_a_worktree_is_not_this_one() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let id = yard.core.add(&root).await.unwrap();
    let main = yard.open(&root).await;
    let tree = yard.path("oar");
    let checkout = Checkout::New { name: branch("oar"), from: Revision::Head };
    done(&main, Command::AddWorktree(tree.clone(), checkout)).await;
    let Opening::Ready(repo) = yard.core.open_worktree(id, &tree).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!(yard.store.state().repository(id).unwrap().last_worktree.as_deref(), Some(tree.as_path()));
    repo.leave();
    patiently(|| fs::remove_dir_all(&tree));
    yard.boat("oar", &[("other", "other\n")]);

    let Err(failure) = yard.core.open_worktree(id, &tree).await else { panic!("it is another one") };
    assert!(matches!(failure.kind, FailureKind::RepositoryGone(_)), "{failure:?}");
    let Opening::Ready(repo) = yard.core.open(id).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!((repo.folder(), repo.branch()), (root, Some(branch("main"))));
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_trash_refuses_stays_open() {
    let yard = yard_with("http://127.0.0.1:9", false);
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    assert_eq!(yard.core.trash_folder(repo.id()).await.unwrap_err().kind, FailureKind::NoTrash);
    assert_eq!(yard.core.repositories("").len(), 1);
    assert!(repo.branches("").await.is_ok());
    // It is watched again.
    fs::write(root.join("a"), "two\n").unwrap();
    yard.until(|| repo.status().is_some_and(|status| !status.is_clean())).await;
}

/// A secret that was taken out of the commit must not be in it because the user looked at something else.
#[tokio::test(flavor = "multi_thread")]
async fn what_was_taken_out_stays_out_when_the_repository_was_left() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    fs::write(root.join(".env"), "KEY=1\n").unwrap();
    fs::write(root.join("a"), "two\n").unwrap();
    let repo = yard.open(&root).await;
    let id = repo.id();
    repo.choose(&[path(".env")], false);
    repo.leave();
    yard.open(&yard.boat("oar", &[])).await;
    let Opening::Ready(repo) = yard.core.open(id).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!(repo.changes(&ChangeFilter::default()).unwrap().chosen(), 1);
    // A look at the repository while it is open changes nothing in that.
    repo.refresh().await.unwrap();
    done(&repo, commit("second")).await;
    assert_eq!(yard.git(&root, &["show", "--format=", "--name-only"]), "a");
    // Each worktree has its own.
    let tree = yard.path("tree");
    let checkout = Checkout::New { name: branch("oar"), from: Revision::Head };
    done(&repo, Command::AddWorktree(tree.clone(), checkout)).await;
    fs::write(tree.join(".env"), "KEY=2\n").unwrap();
    let Opening::Ready(other) = yard.core.open_worktree(id, &tree).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!(other.changes(&ChangeFilter::default()).unwrap().chosen(), 1);
    let Opening::Ready(repo) = yard.core.open_worktree(id, &root).await.unwrap() else { panic!("it starts nothing") };
    assert_eq!(repo.changes(&ChangeFilter::default()).unwrap().chosen(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn of_two_openings_one_is_left() {
    let yard = yard();
    let id = yard.core.add(&yard.boat("lamp", &[])).await.unwrap();
    let (one, two) = tokio::join!(yard.core.open(id), yard.core.open(id));
    let (Ok(Opening::Ready(one)), Ok(Opening::Ready(two))) = (one, two) else { panic!("it starts nothing") };
    let answers = [one.branches("").await, two.branches("").await];
    assert_eq!(answers.iter().filter(|answer| answer.is_ok()).count(), 1);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_clone_comes_into_the_list_and_a_stopped_one_leaves_nothing() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let request = |name: &str| CloneRequest {
        address: RemoteAddress::parse(root.to_str().unwrap()).unwrap(),
        folder: yard.path(name),
        branch: None,
        submodules: false,
    };
    let id = yard.core.clone_repository(1, request("copy"), None, CancellationToken::new()).await.unwrap();
    assert!(yard.path("copy/a").exists() && yard.heard(&Event::List));
    assert!(matches!(yard.core.open(id).await.unwrap(), Opening::Ready(_)));
    let stop = CancellationToken::new();
    stop.cancel();
    let stopped = yard.core.clone_repository(2, request("never"), None, stop).await;
    assert_eq!(stopped.unwrap_err().kind, FailureKind::Cancelled);
    assert!(!yard.path("never").exists());
}

/// What the app remembers of a remote counts after a restart: the folder that the user chose, and where a repository that is gone came from.
#[tokio::test(flavor = "multi_thread")]
async fn remotes_are_remembered_over_a_restart() {
    let yard = yard();
    let (root, strange) = (yard.boat("lamp", &[("a", "one\n")]), yard.boat("strange", &[]));
    let request = CloneRequest {
        address: RemoteAddress::parse(root.to_str().unwrap()).unwrap(),
        folder: yard.path("copy"),
        branch: None,
        submodules: false,
    };
    let id = yard.core.clone_repository(1, request, None, CancellationToken::new()).await.unwrap();
    // Nobody chose this folder: it stands in the configuration.
    yard.git(&strange, &["remote", "add", "origin", root.to_str().unwrap()]);
    let other = yard.open(&strange).await.id();
    yard.core.rename(id, Some("Lighthouse"));

    let yard = yard.again().await;
    // Whoever holds a repository holds the app that is to end.
    {
        let Opening::Ready(repo) = yard.core.open(id).await.unwrap() else { panic!("it starts nothing") };
        done(&repo, Command::Fetch(None)).await;
        let Opening::Ready(repo) = yard.core.open(other).await.unwrap() else { panic!("it starts nothing") };
        assert!(matches!(run(&repo, Command::Fetch(None)).await.unwrap_err().kind, FailureKind::FolderNotChosen(_)));
    }

    fs::remove_dir_all(yard.path("copy")).unwrap();
    patiently(|| fs::remove_dir_all(&strange));
    let yard = yard.again().await;
    let Err(failure) = yard.core.open(id).await else { panic!("it is gone") };
    assert!(matches!(failure.kind, FailureKind::RepositoryGone(_)));
    yard.core.clone_again(2, id, CancellationToken::new()).await.unwrap();
    assert!(yard.path("copy/a").exists());
    let row = yard.core.repositories("light").remove(0).rows.remove(0);
    assert_eq!((row.id, row.name.as_str(), row.is_missing), (id, "Lighthouse", false));
    assert!(matches!(yard.core.open(id).await.unwrap(), Opening::Ready(_)));
    let refused = yard.core.clone_again(3, other, CancellationToken::new()).await;
    assert_eq!(refused.unwrap_err().kind, FailureKind::NotFound);
    assert!(!strange.exists());
}

/// The user's word for a folder that the configuration names lasts over a restart, and no longer than the remote.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_is_a_remote_once_the_user_agrees() {
    let yard = yard();
    let (root, strange) = (yard.boat("lamp", &[("a", "one\n")]), yard.boat("strange", &[]));
    yard.git(&strange, &["remote", "add", "origin", root.to_str().unwrap()]);
    let id = {
        let repo = yard.open(&strange).await;
        assert_eq!(run(&repo, Command::Fetch(None)).await.unwrap_err().kind, FailureKind::FolderNotChosen(root.clone()));
        repo.use_folder();
        done(&repo, Command::Fetch(None)).await;
        repo.id()
    };

    let yard = yard.again().await;
    let Opening::Ready(repo) = yard.core.open(id).await.unwrap() else { panic!("it starts nothing") };
    done(&repo, Command::Fetch(None)).await;
    done(&repo, Command::RemoveRemote(RemoteName::origin())).await;
    yard.git(&strange, &["remote", "add", "origin", root.to_str().unwrap()]);
    repo.refresh().await.unwrap();
    assert_eq!(run(&repo, Command::Fetch(None)).await.unwrap_err().kind, FailureKind::FolderNotChosen(root));
}

#[tokio::test(flavor = "multi_thread")]
async fn nothing_is_cloned_over_what_is_there() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    yard.git(&root, &["remote", "add", "origin", "https://git.example/harbour/lamp.git"]);
    let id = yard.open(&root).await.id();
    let refused = yard.core.clone_again(1, id, CancellationToken::new()).await;
    assert!(matches!(refused.unwrap_err().kind, FailureKind::Exists(_)));
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "one\n");
}

/// The first start and the settings write into the user's own file, and nothing but what they changed.
#[tokio::test(flavor = "multi_thread")]
async fn the_users_own_settings_need_no_repository() {
    let yard = yard();
    let known = yard.core.own_settings().await.unwrap();
    assert_eq!((known.name.as_deref(), known.default_branch.as_deref()), (Some("Mara"), Some("main")));
    let new = OwnSettings { name: Some(" Mara Keel ".into()), default_branch: Some(String::new()), ..known.clone() };
    yard.core.set_own_settings(new).await.unwrap();
    let now = yard.core.own_settings().await.unwrap();
    assert_eq!(now, OwnSettings { name: Some("Mara Keel".into()), email: known.email, default_branch: None });
    for wrong in [
        OwnSettings { name: Some("Mara <x>".into()), ..now.clone() },
        OwnSettings { name: Some("Other".into()), email: Some("a@b\nc".into()), ..now.clone() },
        OwnSettings { name: Some("Other".into()), default_branch: Some("a..b".into()), ..now.clone() },
    ] {
        assert!(yard.core.set_own_settings(wrong).await.is_err());
        assert_eq!(yard.core.own_settings().await.unwrap(), now, "nothing of it was written");
    }
}

/// It counts for every program that uses Git, so it stands in the user's own file and is for this folder alone.
#[tokio::test(flavor = "multi_thread")]
async fn an_owner_is_trusted_for_one_folder() {
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    yard.core.trust_owner(&root).await.unwrap();
    yard.core.trust_owner(&root).await.unwrap();
    let all = yard.git(&root, &["config", "--global", "--get-all", "safe.directory"]);
    assert_eq!(all.lines().count(), 1, "{all}");
    assert!(all.ends_with("lamp"), "{all}");
}

#[tokio::test(flavor = "multi_thread")]
async fn what_the_app_was_started_for_is_opened_or_asked_about() {
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    yard.git(&root, &["remote", "add", "origin", "git@github.com:harbour/lamp.git"]);
    let Arrival::Open(id) = yard.core.arrived(Request::OpenFolder(root)).await.unwrap() else { panic!("it is a repository") };
    fs::create_dir(yard.path("empty")).unwrap();
    let empty = yard.core.arrived(Request::OpenFolder(yard.path("empty"))).await;
    assert_eq!(empty, Ok(Arrival::NoRepository(yard.path("empty"))));
    yard.core.look_at_all().await;
    let address = |text: &str| Request::from_address(text).unwrap();
    assert_eq!(yard.core.arrived(address("https://github.com/harbour/lamp")).await, Ok(Arrival::Open(id)));
    let other = RemoteAddress::parse("https://github.com/harbour/keel").unwrap();
    assert_eq!(yard.core.arrived(address("https://github.com/harbour/keel")).await, Ok(Arrival::Clone(other)));
    assert_eq!(yard.core.repositories("").iter().map(|group| group.rows.len()).sum::<usize>(), 1, "nothing was cloned");
}

/// Somebody is signed in at GitHub, for which `mock` stands in.
async fn signed_in(yard: &Yard) -> AccountId {
    let id = AccountId { service: ServiceKind::GitHub, host: Host::parse("github.com").unwrap(), user: "7".into() };
    let secret = json!({
        "version": 1, "login": "mara", "access": "first-access", "refresh": null, "ends": null, "life": null,
        "client": "made-up-client-id", "client_secret": null, "redirect": null
    });
    yard.secrets.write("github:github.com:7", "a test", &secret.to_string().into()).await.unwrap();
    let account = Account { id: id.clone(), login: "mara".into(), name: "Mara".into(), emails: Vec::new(), avatar: None };
    yard.store.change_state(|state| state.put_account(account));
    id
}

#[tokio::test(flavor = "multi_thread")]
async fn signing_out_forgets_the_account_everywhere() {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    let account = signed_in(&yard).await;
    Mock::given(method("GET"))
        .and(path_regex("/user/repos$"))
        .respond_with(ResponseTemplate::new(200).set_body_json(json!([])))
        .mount(&mock)
        .await;
    assert!(yard.core.repositories_of(&account, None).await.unwrap().items.is_empty());
    assert_eq!(yard.core.sign_out(&account).await, Ok(Revoked::NotOffered));
    assert!(yard.core.accounts().is_empty() && yard.secrets.keys().is_empty() && yard.heard(&Event::Accounts));
    let after = yard.core.repositories_of(&account, None).await.unwrap_err();
    assert_eq!(after.kind, FailureKind::SignIn("github.com".into()));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sign_in_that_counts_no_longer_is_told() {
    let mock = MockServer::start().await;
    let yard = yard_with(&mock.uri(), true);
    let account = signed_in(&yard).await;
    Mock::given(method("GET")).respond_with(ResponseTemplate::new(401).set_body_json(json!({}))).mount(&mock).await;
    let asked = tokio::time::timeout(Duration::from_secs(20), yard.core.repositories_of(&account, None)).await.unwrap();
    assert!(matches!(asked.unwrap_err().kind, FailureKind::SignIn(_)));
    assert!(yard.heard(&Event::SignInAgain(account)));
    assert_eq!(yard.core.accounts().len(), 1, "the account stays, so that it can sign in again");
}
