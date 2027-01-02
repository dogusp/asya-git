//! Branches, tags, stashes and remotes.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

#[cfg(unix)]
use asya_for_git_git::UndoState;
use asya_for_git_git::{Carry, Control, Delete, Joined, Lease, Pull, PullBranch, Pulled, Push, Repository, ResetKind, Switch};
use asya_for_git_model::{FailureKind, RefName, RemoteAddress, RemoteName, StashOrigin, TagName};
use common::{Boat, Harbour, branch, commit, exists, kind, path, read, status};

/// The user chose the folder of the test as a remote.
fn folders() -> Control {
    Control { folders: true, ..Control::default() }
}

fn origin() -> RemoteName {
    RemoteName::new("origin").unwrap()
}

/// A repository, one at a server, and another clone of it.
fn fleet(harbour: &Harbour) -> (Boat, Boat, Boat) {
    let ours = harbour.init("ours", &[]);
    ours.write("a", "1\n2\n3\n");
    ours.commit("One");
    let server = harbour.init("server", &["--bare"]);
    ours.git(&["remote", "add", "origin", server.root.to_str().unwrap()]);
    ours.git(&["push", "-q", "-u", "origin", "main"]);
    ours.git(&["clone", "-q", server.root.to_str().unwrap(), "../theirs"]);
    let theirs = harbour.boat("theirs");
    (ours, server, theirs)
}

fn push_main() -> Push {
    Push { remote: origin(), branch: Some((branch("main"), branch("main"))), follow: false, tags: Vec::new(), force: None, hooks: true }
}

#[tokio::test]
async fn switching_loses_nothing() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "side\n");
    boat.write("secret", "theirs\n");
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write(".git/info/exclude", "secret\n");
    boat.write("a", "work\n");
    let repository = harbour.open(&boat).await;
    let to_side = Switch::Branch(branch("side"));
    let switch = |carry| {
        let (repository, to_side) = (&repository, &to_side);
        async move { repository.switch(to_side, carry, &Control::default()).await }
    };
    assert_eq!(kind(switch(Carry::Bring).await), FailureKind::WouldOverwrite(vec![path("a")]));

    // Git writes over an ignored file without a word.
    boat.write("secret", "mine\n");
    assert_eq!(kind(switch(Carry::Stash { replace: false }).await), FailureKind::WouldOverwrite(vec![path("secret")]));
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "secret").as_str()), ("work\n", "mine\n"));
    assert_eq!(repository.stashes().await.unwrap(), []);
    std::fs::remove_file(boat.root.join("secret")).unwrap();

    boat.write("new", "new\n");
    let done = switch(Carry::Stash { replace: false }).await.unwrap();
    assert_eq!((read(&boat, "a").as_str(), exists(&boat.root.join("new"))), ("side\n", false));
    assert_eq!(repository.stashes().await.unwrap()[0].origin, StashOrigin::Ours(branch("main")));
    let main = Switch::Branch(branch("main"));
    repository.switch(&main, Carry::Bring, &Control::default()).await.unwrap();
    repository.rename_branch(&branch("main"), &branch("trunk"), &Control::default()).await.unwrap();
    let stashes = repository.stashes().await.unwrap();
    assert_eq!((stashes.len(), &stashes[0].origin), (1, &StashOrigin::Ours(branch("trunk"))));
    assert_eq!(Some(&stashes[0].commit), done.stash.as_ref());
    boat.write("new", "in the way\n");
    let blocked = repository.unstash(&stashes[0].commit, &Control::default()).await;
    assert_eq!(kind(blocked), FailureKind::WouldOverwrite(vec![path("new")]));
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "new").as_str()), ("1\n", "in the way\n"));
    std::fs::remove_file(boat.root.join("new")).unwrap();
    let undo = repository.unstash(&stashes[0].commit, &Control::default()).await.unwrap().unwrap();
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "new").as_str(), boat.id("HEAD")), ("work\n", "new\n", first));
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(repository.stashes().await.unwrap()[0].commit, stashes[0].commit);
    // It can simply be dropped again, so there is nothing to take back twice.
    assert_eq!(repository.undos().await.unwrap(), []);
}

#[tokio::test]
async fn a_stash_that_comes_back_into_conflict_is_kept() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("other", "1\n");
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    boat.write("a", "put aside\n");
    boat.write("other", "put aside too\n");
    boat.write("new", "new\n");
    let stash = repository.stash(false, &Control::default()).await.unwrap();
    boat.write("a", "committed since\n");
    let head = boat.commit("Two");
    let ended = repository.unstash(&stash, &Control::default()).await;
    assert_eq!(kind(ended), FailureKind::Conflicts(vec![path("a")]));
    // Both sides stand in the file, the rest is back, and all of it is still in the stash.
    let both = read(&boat, "a");
    assert!(both.contains("put aside\n") && both.contains("committed since\n"), "{both}");
    assert_eq!((read(&boat, "other").as_str(), read(&boat, "new").as_str(), boat.id("HEAD")), ("put aside too\n", "new\n", head));
    assert_eq!(repository.stashes().await.unwrap()[0].commit, stash);
    assert_eq!(boat.git(&["show", &format!("{stash}:a")]), "put aside");
}

#[tokio::test]
async fn there_is_one_stash_for_a_branch_and_others_are_left_alone() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.write("a", "terminal\n");
    boat.git(&["stash", "push", "-q", "-m", "By hand"]);
    let repository = harbour.open(&boat).await;
    assert_eq!(kind(repository.stash(false, &Control::default()).await), FailureKind::NothingToCommit);
    boat.write("a", "first\n");
    boat.git(&["add", "a"]);
    let first = repository.stash(false, &Control::default()).await.unwrap();
    boat.write("a", "second\n");
    assert_eq!(kind(repository.stash(false, &Control::default()).await), FailureKind::Exists("main".into()));
    let second = repository.stash(true, &Control::default()).await.unwrap();
    let stashes = repository.stashes().await.unwrap();
    assert_eq!(stashes.iter().map(|stash| &stash.commit).collect::<Vec<_>>(), [&second, &boat.id("stash@{1}")]);
    assert_eq!(repository.stash_files(&second).await.unwrap(), [path("a")]);
    // The one that was replaced can be had again.
    assert_eq!(repository.undos().await.unwrap()[0].kept, [first]);
    boat.write("a", "busy\n");
    assert_eq!(repository.stash_in_the_way(&second).await.unwrap(), [path("a")]);
    assert!(matches!(kind(repository.unstash(&second, &Control::default()).await), FailureKind::WouldOverwrite(_)));
    boat.git(&["checkout", "-q", "a"]);
    let by_hand = boat.id("stash@{1}");
    assert_eq!(repository.unstash(&by_hand, &Control::default()).await.unwrap(), None);
    assert_eq!((read(&boat, "a").as_str(), repository.stashes().await.unwrap().len()), ("terminal\n", 2));
}

#[tokio::test]
async fn deleted_branches_and_tags_come_back() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    repository.create_branch(&branch("side"), None, false, &Control::default()).await.unwrap();
    assert_eq!(kind(repository.create_branch(&branch("side"), None, false, &Control::default()).await), FailureKind::Exists("side".into()));
    repository.switch(&Switch::Branch(branch("side")), Carry::Bring, &Control::default()).await.unwrap();
    let tip = boat.commit("Only here");
    let mut delete = Delete { name: branch("side"), not_merged: false, at_remote: None };
    assert!(matches!(kind(repository.delete_branch(&delete, &Control::default()).await), FailureKind::BranchElsewhere(_)));
    repository.switch(&Switch::Branch(branch("main")), Carry::Bring, &Control::default()).await.unwrap();
    assert_eq!(kind(repository.delete_branch(&delete, &Control::default()).await), FailureKind::NotMerged(branch("side")));
    delete.not_merged = true;
    let undo = repository.delete_branch(&delete, &Control::default()).await.unwrap();
    boat.git(&["reflog", "expire", "--expire=now", "--all"]);
    boat.git(&["gc", "-q", "--prune=now"]);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("side"), tip);

    let tag = TagName::new("v1").unwrap();
    repository.create_tag(&tag, &tip, Some("One\n\n# not a remark"), &Control::default()).await.unwrap();
    let object = boat.id("v1");
    let undo = repository.delete_tag(&tag, None, &Control::default()).await.unwrap();
    boat.git(&["gc", "-q", "--prune=now"]);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((boat.id("v1"), boat.git(&["tag", "-l", "--format=%(contents)"])), (object, "One\n\n# not a remark".into()));
}

#[tokio::test]
async fn before_the_first_commit_only_the_name_changes() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let repository = harbour.open(&boat).await;
    repository.create_branch(&branch("first"), None, false, &Control::default()).await.unwrap();
    assert_eq!(status(&repository).await.head.branch(), Some(&branch("first")));
}

#[tokio::test]
async fn a_folder_is_opened_only_if_the_user_chose_it() {
    let harbour = Harbour::new();
    let (ours, server, _) = fleet(&harbour);
    let repository = harbour.open(&ours).await;
    let fetched = repository.fetch(None, true, &Control::default()).await.unwrap();
    assert_eq!(fetched[0].failure.as_ref().unwrap().kind, FailureKind::FolderNotChosen(server.root.clone()));
    assert!(matches!(kind(repository.push(&push_main(), &Control::default()).await), FailureKind::FolderNotChosen(_)));
    assert_eq!(repository.fetch(None, true, &folders()).await.unwrap()[0].failure, None);
}

/// Git tidies up beside whatever comes next. What is fetched in the background leaves nothing at work, and the user's own fetch does it.
#[tokio::test]
async fn git_tidies_up_after_a_fetch_only_if_it_may() {
    let harbour = Harbour::new();
    let (ours, _, _) = fleet(&harbour);
    // One task that is always due, and git waits for it.
    for (name, value) in [
        ("maintenance.auto", "true"),
        ("maintenance.autoDetach", "false"),
        ("maintenance.gc.enabled", "false"),
        ("maintenance.commit-graph.enabled", "true"),
        ("maintenance.commit-graph.auto", "-1"),
    ] {
        ours.git(&["config", name, value]);
    }
    let repository = harbour.open(&ours).await;
    let chain = ours.git_dir().join("objects/info/commit-graphs/commit-graph-chain");
    assert_eq!(repository.fetch(None, true, &folders()).await.unwrap()[0].failure, None);
    assert!(!exists(&chain));
    assert_eq!(repository.fetch(None, true, &Control { tidies: true, ..folders() }).await.unwrap()[0].failure, None);
    assert!(exists(&chain));
}

#[tokio::test]
async fn pulling_asks_how_to_join() {
    let harbour = Harbour::new();
    let (ours, _, theirs) = fleet(&harbour);
    let repository = harbour.open(&ours).await;
    let up_to_date = repository.pull(None, &folders()).await.unwrap();
    assert_eq!(up_to_date, Pulled::Joined(Joined::UpToDate));
    theirs.write("b", "theirs\n");
    let there = theirs.commit("Theirs");
    theirs.git(&["push", "-q"]);
    let before = ours.id("HEAD");
    let Pulled::Joined(Joined::Done { undo }) = repository.pull(None, &folders()).await.unwrap() else { panic!() };
    assert_eq!(ours.id("HEAD"), there);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((ours.id("HEAD"), exists(&ours.root.join("b"))), (before, false));

    ours.write("c", "ours\n");
    let own = ours.commit("Ours");
    assert_eq!(repository.pull(None, &folders()).await.unwrap(), Pulled::Diverged { ahead: 1, behind: 1 });
    assert_eq!(kind(repository.pull(Some(Pull::FastForwardOnly), &folders()).await), FailureKind::BehindRemote);
    let Pulled::Joined(Joined::Done { undo }) = repository.pull(Some(Pull::Merge), &folders()).await.unwrap() else { panic!() };
    assert_eq!(ours.git(&["log", "-1", "--format=%s %P"]), format!("Merge remote-tracking branch 'origin/main' {own} {there}"));
    repository.take_back(undo, &Control::default()).await.unwrap();
    ours.git(&["config", "pull.rebase", "true"]);
    let Pulled::Joined(Joined::Done { undo }) = repository.pull(None, &folders()).await.unwrap() else { panic!() };
    assert_eq!(ours.id("HEAD^"), there);
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((ours.id("HEAD"), read(&ours, "c").as_str()), (own, "ours\n"));
}

#[tokio::test]
async fn force_replaces_only_what_the_user_saw() {
    let harbour = Harbour::new();
    let (ours, server, theirs) = fleet(&harbour);
    let repository = harbour.open(&ours).await;
    let seen = ours.id("HEAD");
    theirs.write("b", "theirs\n");
    let there = theirs.commit("Theirs");
    theirs.git(&["push", "-q"]);
    ours.write("a", "other\n");
    ours.git(&["commit", "-q", "-a", "--amend", "-m", "Other"]);
    assert_eq!(kind(repository.push(&push_main(), &folders()).await), FailureKind::BehindRemote);
    let force = |id| Push { force: Some(Lease::At(id)), ..push_main() };
    assert_eq!(kind(repository.push(&force(seen), &folders()).await), FailureKind::LeaseLost);
    assert_eq!(server.id("main"), there);
    repository.fetch(None, false, &folders()).await.unwrap();
    repository.push(&force(there.clone()), &folders()).await.unwrap().unwrap();
    assert_eq!((server.id("main"), &repository.undos().await.unwrap()[0].kept), (ours.id("HEAD"), &vec![there]));
}

#[tokio::test]
async fn publishing_with_a_tag_and_deleting_at_the_remote() {
    let harbour = Harbour::new();
    let (ours, server, _) = fleet(&harbour);
    ours.git(&["checkout", "-q", "-b", "side"]);
    let tip = ours.commit("Side");
    ours.git(&["tag", "v1"]);
    ours.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&ours).await;
    let push =
        Push { branch: Some((branch("side"), branch("side"))), follow: true, tags: vec![TagName::new("v1").unwrap()], ..push_main() };
    repository.push(&push, &folders()).await.unwrap();
    assert_eq!((server.id("side"), server.id("v1")), (tip.clone(), tip.clone()));
    assert_eq!(ours.git(&["config", "branch.side.merge"]), "refs/heads/side");
    let delete = Delete { name: branch("side"), not_merged: true, at_remote: Some((origin(), branch("side"), ours.id("main"))) };
    assert_eq!(kind(repository.delete_branch(&delete, &folders()).await), FailureKind::LeaseLost);
    assert_eq!((ours.id("side"), server.id("side")), (tip.clone(), tip.clone()));
    let delete = Delete { at_remote: Some((origin(), branch("side"), tip.clone())), ..delete };
    let undo = repository.delete_branch(&delete, &folders()).await.unwrap();
    assert_eq!(server.git(&["branch", "--list", "side"]), "");
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!((ours.id("side"), ours.git(&["config", "branch.side.merge"]).as_str()), (tip, "refs/heads/side"));
}

#[tokio::test]
async fn remotes_come_and_go() {
    let harbour = Harbour::new();
    let (ours, server, _) = fleet(&harbour);
    let repository = harbour.open(&ours).await;
    let address = RemoteAddress::parse("https://git.example/boats/lamp.git").unwrap();
    let more = RemoteName::new("more").unwrap();
    repository.add_remote(&more, &address, &Control::default()).await.unwrap();
    assert_eq!(kind(repository.add_remote(&more, &address, &Control::default()).await), FailureKind::Exists("more".into()));
    let other = RemoteAddress::parse("git@git.example:boats/lamp.git").unwrap();
    repository.change_remote(&more, &other, &Control::default()).await.unwrap();
    assert_eq!(ours.git(&["remote", "get-url", "more"]), "git@git.example:boats/lamp.git");
    let undo = repository.remove_remote(&origin(), &Control::default()).await.unwrap();
    assert_eq!(ours.git(&["for-each-ref", "refs/remotes"]), "");
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(
        (ours.git(&["remote", "get-url", "origin"]), ours.id("origin/main")),
        (server.root.to_str().unwrap().into(), ours.id("main"))
    );
    assert_eq!(status(&repository).await.upstream.unwrap().remote, origin());
}

#[tokio::test]
async fn the_branch_of_a_pull_request_is_checked_out() {
    let harbour = Harbour::new();
    let (ours, server, theirs) = fleet(&harbour);
    theirs.write("b", "theirs\n");
    let tip = theirs.commit("Theirs");
    theirs.git(&["push", "-q", "origin", "HEAD:refs/heads/lamp", "HEAD:refs/pull/5/head"]);
    let repository = harbour.open(&ours).await;
    let request = |source: &str, name: &str| PullBranch {
        remote: origin(),
        address: None,
        source: RefName::new(source).unwrap(),
        name: branch(name),
    };
    repository.check_out_pull_request(&request("refs/heads/lamp", "lamp"), Carry::Bring, &folders()).await.unwrap();
    assert_eq!((ours.id("HEAD"), ours.git(&["config", "branch.lamp.merge"]).as_str()), (tip.clone(), "refs/heads/lamp"));
    repository.check_out_pull_request(&request("refs/pull/5/head", "pr-5"), Carry::Bring, &folders()).await.unwrap();
    assert_eq!((ours.id("HEAD"), ours.git(&["branch", "--show-current"]).as_str()), (tip, "pr-5"));
    assert!(server.root.is_dir());
}

#[tokio::test]
async fn a_reset_can_be_taken_back_whole() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.write("a", "2\n");
    let second = boat.commit("Two");
    let repository: Repository = harbour.open(&boat).await;
    for kind in [ResetKind::Soft, ResetKind::Mixed, ResetKind::Hard] {
        boat.write("a", "staged\n");
        boat.git(&["add", "a"]);
        boat.write("a", "work\n");
        boat.write("new", "new\n");
        let undo = repository.reset(&first, &second, kind, &Control::default()).await.unwrap();
        assert_eq!(boat.id("HEAD"), first);
        assert_eq!(read(&boat, "a"), if kind == ResetKind::Hard { "1\n" } else { "work\n" }, "{kind:?}");
        assert_eq!(read(&boat, "new"), "new\n");
        repository.take_back(undo, &Control::default()).await.unwrap();
        assert_eq!((boat.id("HEAD"), read(&boat, "a").as_str(), boat.git(&["show", ":a"])), (second.clone(), "work\n", "staged".into()));
        assert_eq!(repository.stashes().await.unwrap(), []);
    }
    assert_eq!(boat.id(&format!("{second}^")), first);
    commit(&repository, "Three", &["a"]).await.unwrap();
}

#[tokio::test]
async fn a_stash_is_replaced_only_when_the_switch_is_done() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("secret", "theirs\n");
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    boat.write("a", "old work\n");
    let old = repository.stash(false, &Control::default()).await.unwrap();
    boat.write("a", "new work\n");
    boat.write(".git/info/exclude", "secret\n");
    boat.write("secret", "mine\n");
    let switch = || async { repository.switch(&Switch::Branch(branch("side")), Carry::Stash { replace: true }, &Control::default()).await };
    assert_eq!(kind(switch().await), FailureKind::WouldOverwrite(vec![path("secret")]));
    let stashes = repository.stashes().await.unwrap();
    assert_eq!((stashes.len(), &stashes[0].commit, read(&boat, "a").as_str()), (1, &old, "new work\n"));
    assert_eq!(repository.undos().await.unwrap(), []);
    std::fs::remove_file(boat.root.join("secret")).unwrap();
    let done = switch().await.unwrap();
    let stashes = repository.stashes().await.unwrap();
    assert_eq!((stashes.len(), Some(&stashes[0].commit), done.not_replaced), (1, done.stash.as_ref(), None));
    assert_eq!(repository.undos().await.unwrap()[0].kept, [old]);
}

/// `side` changes a file in a folder where nobody may write.
#[cfg(unix)]
#[tokio::test]
async fn a_switch_that_fails_after_the_stash_gives_everything_back() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("shut/b", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "side\n");
    boat.write("shut/b", "side\n");
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    let repository = harbour.open(&boat).await;
    boat.write("a", "old work\n");
    let old = repository.stash(false, &Control::default()).await.unwrap();
    boat.write("a", "staged\n");
    boat.git(&["add", "a"]);
    boat.write("a", "work\n");
    boat.write("new", "new\n");
    let Some(shut) = common::shut(&boat.root.join("shut")) else { return };
    let to = Switch::Branch(branch("side"));
    repository.switch(&to, Carry::Stash { replace: true }, &Control::default()).await.unwrap_err();
    drop(shut);
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "new").as_str(), read(&boat, "shut/b").as_str()), ("work\n", "new\n", "1\n"));
    assert_eq!((boat.git(&["show", ":a"]), boat.git(&["branch", "--show-current"])), ("staged".into(), "main".into()));
    let stashes: Vec<_> = repository.stashes().await.unwrap().into_iter().map(|stash| stash.commit).collect();
    assert_eq!(stashes, [old]);
}

/// Git makes the stash, takes some files away and fails at one in a folder where nobody may write.
#[cfg(unix)]
#[tokio::test]
async fn a_stash_that_fails_in_the_middle_gives_everything_back() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("shut/b", "1\n");
    let head = boat.commit("One");
    boat.write("a", "work\n");
    boat.write("new", "new\n");
    boat.write("shut/b", "work\n");
    boat.write("shut/new", "new here\n");
    let repository = harbour.open(&boat).await;
    let Some(shut) = common::shut(&boat.root.join("shut")) else { return };
    let stashed = repository.stash(false, &Control::default()).await;
    let reset = repository.reset(&head, &head, ResetKind::Hard, &Control::default()).await;
    drop(shut);
    assert!(stashed.is_err() && reset.is_err());
    for (name, content) in [("a", "work\n"), ("new", "new\n"), ("shut/b", "work\n"), ("shut/new", "new here\n")] {
        assert_eq!(read(&boat, name), content);
    }
    assert_eq!((repository.stashes().await.unwrap(), repository.undos().await.unwrap()), (Vec::new(), Vec::new()));
}

#[tokio::test]
async fn a_mixed_reset_is_whole_or_not_done() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.write("a", "2\n");
    let second = boat.commit("Two");
    let repository = harbour.open(&boat).await;
    let lock = boat.git_dir().join("index.lock");
    std::fs::write(&lock, "").unwrap();
    let ended = repository.reset(&first, &second, ResetKind::Mixed, &Control::default()).await;
    assert_eq!(kind(ended), FailureKind::Locked(lock.clone()));
    std::fs::remove_file(lock).unwrap();
    assert_eq!((boat.id("HEAD"), repository.undos().await.unwrap()), (second, Vec::new()));
    assert_eq!(status(&repository).await.changes, []);
}

#[cfg(unix)]
#[tokio::test]
async fn files_a_sparse_checkout_leaves_out_are_not_written_when_a_switch_fails() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["in/a", "out/b"] {
        boat.write(name, "1\n");
    }
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    for name in ["in/a", "out/b"] {
        boat.write(name, "side\n");
    }
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.git(&["sparse-checkout", "set", "in"]);
    assert!(!exists(&boat.root.join("out")));
    let repository = harbour.open(&boat).await;
    let Some(shut) = common::shut(&boat.root.join("in")) else { return };
    repository.switch(&Switch::Branch(branch("side")), Carry::Bring, &Control::default()).await.unwrap_err();
    drop(shut);
    assert_eq!((read(&boat, "in/a").as_str(), exists(&boat.root.join("out"))), ("1\n", false));
    assert_eq!(status(&repository).await.changes, []);
}

/// The server does it and is gone before it can say so.
#[cfg(unix)]
#[tokio::test]
async fn what_a_remote_may_have_lost_stays_kept() {
    let harbour = Harbour::new();
    let (ours, server, _) = fleet(&harbour);
    let there = ours.id("HEAD");
    ours.git(&["push", "-q", "origin", "main:side"]);
    ours.write("a", "other\n");
    ours.git(&["commit", "-q", "-a", "--amend", "-m", "Other"]);
    let hooks = server.root.join("hooks");
    std::fs::create_dir_all(&hooks).unwrap();
    let hook = hooks.join("reference-transaction");
    std::fs::write(&hook, "#!/bin/sh\nif [ \"$1\" = committed ]; then kill -9 $PPID; fi\n").unwrap();
    common::can_run(&hook);
    let repository = harbour.open(&ours).await;
    let push = Push { force: Some(Lease::At(there.clone())), ..push_main() };
    repository.push(&push, &folders()).await.unwrap_err();
    assert_eq!(server.id("main"), ours.id("HEAD"), "the server has done it");
    let undo = repository.undos().await.unwrap().remove(0);
    assert_eq!((undo.state, &undo.kept), (UndoState::OnlyKept, &vec![there.clone()]));

    repository.delete_remote_branch(&origin(), &branch("side"), &there, &folders()).await.unwrap_err();
    let undo = repository.undos().await.unwrap().remove(0);
    assert_eq!((undo.state, &undo.kept), (UndoState::OnlyKept, &vec![there]));
}

#[tokio::test]
async fn where_a_branch_is_pushed_to_comes_back_with_the_remote() {
    let harbour = Harbour::new();
    let (ours, _, _) = fleet(&harbour);
    ours.git(&["config", "branch.main.pushRemote", "origin"]);
    ours.git(&["config", "remote.pushDefault", "origin"]);
    let repository = harbour.open(&ours).await;
    let undo = repository.remove_remote(&origin(), &Control::default()).await.unwrap();
    assert_eq!(ours.git(&["config", "--local", "--name-only", "--list"]).to_lowercase().matches("push").count(), 0);
    repository.take_back(undo, &Control::default()).await.unwrap();
    for key in ["branch.main.pushRemote", "remote.pushDefault"] {
        assert_eq!(ours.git(&["config", "--get-all", key]), "origin");
    }
}

/// It says what git says of a file it could not write, and it changes one. Still it is only a hook.
#[cfg(unix)]
#[tokio::test]
async fn what_a_hook_says_after_a_switch_takes_nothing_back() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "side\n");
    boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    common::hook(&boat, "post-checkout", "echo built >a; echo 'error: unable to write file a' >&2");
    let repository = harbour.open(&boat).await;
    repository.switch(&Switch::Branch(branch("side")), Carry::Bring, &Control::default()).await.unwrap();
    assert_eq!((boat.git(&["branch", "--show-current"]).as_str(), read(&boat, "a").as_str()), ("side", "built\n"));
}
