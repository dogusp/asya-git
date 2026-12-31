//! Branches, tags, remotes, worktrees, stashes and commits.

#![allow(clippy::unwrap_used, reason = "a failing step of a test is a failing test")]

mod common;

use std::path::Path;

use asya_for_git_git::{ConfigKey, STASH_MARK, Scope};
use asya_for_git_model::{BranchName, Head, Revision, SignatureState, StashOrigin, WorktreeState};
use common::{Harbour, object, path};

#[tokio::test]
async fn branches_and_tags() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let first = boat.commit("One");
    boat.git(&["branch", "side/x"]);
    boat.git(&["tag", "light"]);
    boat.git(&["tag", "-a", "v1", "-m", "The first", "-m", "With a body"]);
    boat.commit("Two");
    boat.git(&["worktree", "add", "-q", "../w", "side/x"]);
    let refs = harbour.open(&boat).await.refs().await.unwrap();
    let branches: Vec<_> = refs.branches.iter().map(|branch| (branch.reference.to_string(), branch.elsewhere.clone())).collect();
    assert_eq!(branches, [("refs/heads/main".to_owned(), None), ("refs/heads/side/x".to_owned(), Some(harbour.path("w")))]);
    assert_eq!((&refs.branches[1].tip, refs.branches[0].summary.as_str()), (&first, "Two"));
    let tags: Vec<_> = refs.tags.iter().map(|tag| (tag.name.to_string(), tag.commit.clone(), tag.message.as_deref())).collect();
    assert_eq!(tags, [("light".to_owned(), first.clone(), None), ("v1".to_owned(), first, Some("The first\n\nWith a body"))]);
}

#[tokio::test]
async fn an_empty_repository_has_none_of_them() {
    let harbour = Harbour::new();
    let repository = harbour.open(&harbour.init("a", &[])).await;
    assert_eq!(repository.refs().await.unwrap(), asya_for_git_git::Refs::default());
    assert_eq!(repository.log(&Revision::Head, 0, 10).await.unwrap(), []);
    assert_eq!(repository.history(&Revision::Head, 10).await.unwrap(), []);
    assert_eq!(repository.stashes().await.unwrap(), []);
    assert_eq!(repository.remotes().await.unwrap(), []);
    assert!(repository.log(&Revision::Ref(BranchName::new("none").unwrap().to_ref()), 0, 10).await.is_err());
}

#[tokio::test]
async fn remotes_with_the_addresses_git_uses() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["remote", "add", "origin", "short:boats/paper"]);
    boat.git(&["config", "url.https://git.example/.insteadOf", "short:"]);
    boat.git(&["remote", "add", "up", "https://mara:secret@git.example/up/paper"]);
    boat.git(&["config", "remote.up.pushurl", "git@git.example:mara/paper"]);
    boat.git(&["config", "remote.odd.url", "ext::sh -c x"]);
    let remotes = harbour.open(&boat).await.remotes().await.unwrap();
    let read: Vec<_> = remotes
        .iter()
        .map(|remote| {
            (remote.name.to_string(), remote.fetch.as_ref().map(ToString::to_string), remote.push.as_ref().map(ToString::to_string))
        })
        .collect();
    assert_eq!(
        read,
        [
            ("origin".to_owned(), Some("https://git.example/boats/paper".to_owned()), None),
            ("up".to_owned(), Some("https://git.example/up/paper".to_owned()), Some("git@git.example:mara/paper".to_owned())),
            ("odd".to_owned(), None, None),
        ]
    );
}

#[tokio::test]
async fn worktrees_in_every_state() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.git(&["worktree", "add", "-q", "-b", "side", "../ready"]);
    boat.git(&["worktree", "add", "-q", "--detach", "../locked"]);
    boat.git(&["worktree", "lock", "--reason", "on a stick", "../locked"]);
    boat.git(&["worktree", "add", "-q", "--detach", "../missing"]);
    std::fs::remove_dir_all(harbour.path("missing")).unwrap();
    let worktrees = harbour.open(&boat).await.worktrees().await.unwrap();
    assert_eq!(worktrees[0].folder, boat.root);
    assert!(worktrees[0].main && !worktrees[1].main);
    let state = |name: &str| worktrees.iter().find(|tree| tree.folder == harbour.path(name)).unwrap();
    assert!(matches!(&state("ready").head, Some(Head::Branch(name, _)) if name.to_string() == "side"));
    assert_eq!(state("ready").state, WorktreeState::Ready);
    assert_eq!(state("locked").state, WorktreeState::Locked(Some("on a stick".into())));
    assert_eq!(state("missing").state, WorktreeState::Missing);
}

#[tokio::test]
async fn only_our_stashes_are_ours() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1");
    boat.commit("One");
    boat.write("a", "2");
    boat.git(&["stash", "push", "-q", "-m", "mine"]);
    boat.write("a", "3");
    boat.write("new\u{fc}", "x");
    boat.git(&["stash", "push", "-q", "--include-untracked", "-m", &format!("{STASH_MARK}main")]);
    let repository = harbour.open(&boat).await;
    let stashes = repository.stashes().await.unwrap();
    assert_eq!(stashes.len(), 2);
    assert_eq!(stashes[0].origin, StashOrigin::Ours(BranchName::new("main").unwrap()));
    assert_eq!(stashes[0].files, [path("a"), path("new\u{fc}")]);
    assert_eq!(stashes[0].commit, boat.id("stash@{0}"));
    assert_eq!((&stashes[1].origin, stashes[1].files.len()), (&StashOrigin::Elsewhere, 0));
    assert_eq!(repository.status(10).await.unwrap().stashes, 2);
}

#[tokio::test]
async fn the_history_in_pages() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let ids: Vec<_> = (0..5).map(|number| boat.commit(&format!("Commit {number}\n\nBody\n\nCo-authored-by: Z <z@x.example>"))).collect();
    boat.git(&["tag", "v1", ids[3].as_str()]);
    let repository = harbour.open(&boat).await;
    let page = repository.log(&Revision::Head, 1, 2).await.unwrap();
    assert_eq!(page.iter().map(|commit| commit.summary.as_str()).collect::<Vec<_>>(), ["Commit 3", "Commit 2"]);
    assert_eq!((page[0].body.as_str(), page[0].co_authors.len(), page[0].tags.len()), ("Body", 1, 1));
    assert_eq!((page[0].author.offset, page[0].author.person.email.as_str()), (60, "mara@boats.example"));
    assert_eq!(page[0].parents, [ids[2].clone()]);

    let all = repository.history(&Revision::Head, 100).await.unwrap();
    assert_eq!(all.iter().rev().cloned().collect::<Vec<_>>(), ids);
    let chosen = repository.commits(&[ids[0].clone(), ids[4].clone()]).await.unwrap();
    assert_eq!(chosen.iter().map(|commit| commit.id.clone()).collect::<Vec<_>>(), [ids[0].clone(), ids[4].clone()]);
    assert_eq!(repository.commits(&[]).await.unwrap(), []);

    let range = Revision::Range(Box::new(object(&ids[2])), Box::new(Revision::Head));
    assert_eq!(repository.log(&range, 0, 10).await.unwrap().len(), 2);
    assert_eq!(repository.ahead_behind(&object(&ids[4]), &object(&ids[1])).await.unwrap(), (3, 0));
    assert_eq!(repository.signature(&ids[0]).await.unwrap(), SignatureState::None);
}

#[tokio::test]
async fn a_message_in_another_encoding_is_read() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.write("message", b"S\xfc\xdf\n");
    boat.git(&["-c", "i18n.commitEncoding=ISO-8859-1", "commit", "-q", "--allow-empty", "-F", "message"]);
    let log = harbour.open(&boat).await.log(&Revision::Head, 0, 1).await.unwrap();
    assert_eq!(log[0].summary, "S\u{fc}\u{df}");
}

#[tokio::test]
async fn settings_and_who_commits() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "user.email", "mara@work.example"]);
    let git = harbour.git().await;
    let repository = harbour.open(&boat).await;
    let who = repository.identity().await.unwrap();
    assert_eq!(who.name.map(|name| (name.value, name.scope)), Some(("Mara".to_owned(), Scope::Global)));
    assert_eq!(who.email.map(|email| (email.value, email.scope)), Some(("mara@work.example".to_owned(), Scope::Local)));
    let key = |name: &str| ConfigKey::new(name).unwrap();
    assert_eq!(repository.setting(&key("user.nothing")).await.unwrap(), None);
    assert_eq!(repository.setting(&key("user.email")).await.unwrap().unwrap().scope, Scope::Local);
    assert_eq!(git.global_setting(&key("user.email")).await.unwrap().as_deref(), Some("mara@boats.example"));
    assert_eq!(git.global_setting(&key("user.nothing")).await.unwrap(), None);
}

#[tokio::test]
async fn a_folder_that_went_away_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let repository = harbour.open(&boat).await;
    std::fs::rename(&boat.root, harbour.path("b")).unwrap();
    let failure = repository.status(10).await.unwrap_err();
    assert_eq!(failure.kind, asya_for_git_model::FailureKind::RepositoryGone(boat.root.clone()));
    assert!(!Path::new(&boat.root).exists());
}
