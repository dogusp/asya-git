//! What stands around the daily work: folders of somebody else, folders that go away, pull requests that are checked out, submodules, large files, other
//! programs.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, path::Path};

use asya_for_git_core::{
    Ask, Carry, CloneRequest, Command, Compared, DiffLook, DiffRow, DiffWish, Done, Event, Ignored, Outcome, Pull, PullBranch,
    RemoteButton, Repo, Switch, View, Wanted,
};
use asya_for_git_model::{Failure, FailureKind, ObjectId, RefName, RemoteAddress, RemoteName, TagName};
use common::{Setting, Yard, branch, commit, done, path, patiently, run, yard, yard_of};
use tokio_util::sync::CancellationToken;

/// A clone of a folder that the user chose.
async fn clone_of(yard: &Yard, far: &Path) -> Repo {
    let folder = yard.path("here");
    let address = RemoteAddress::parse(far.to_str().unwrap()).unwrap();
    let request = CloneRequest { address, folder: folder.clone(), branch: None, submodules: false };
    yard.core.clone_repository(1, request, None, CancellationToken::new()).await.unwrap();
    yard.open(&folder).await
}

/// Git's own tests have this variable: every folder belongs to somebody else then.
#[tokio::test(flavor = "multi_thread")]
async fn a_folder_of_somebody_else_opens_after_a_yes_and_no_other_does() {
    let of_the_user = vec![("GIT_TEST_ASSUME_DIFFERENT_OWNER".into(), Some("1".into()))];
    let yard = yard_of(&Setting { service: "http://127.0.0.1:9", has_trash: true, helper: None, of_the_user });
    let (root, other) = (yard.boat("lamp", &[("a", "one\n")]), yard.boat("other", &[]));
    let failure = yard.core.add(&root).await.unwrap_err();
    let FailureKind::OwnedByOther(folder) = failure.kind else { panic!("{failure:?}") };
    yard.core.trust_owner(&folder).await.unwrap();
    // Asked twice, as by two windows: it stands there once.
    yard.core.trust_owner(&folder).await.unwrap();
    assert_eq!(yard.git(&root, &["config", "--global", "--get-all", "safe.directory"]).lines().count(), 1);
    let repo = yard.open(&root).await;
    fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("second")).await;
    assert!(matches!(yard.core.add(&other).await.unwrap_err().kind, FailureKind::OwnedByOther(_)));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_folder_that_was_deleted_for_good_is_told() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let id = yard.core.add(&root).await.unwrap();
    let repo = yard.open(&root).await;
    patiently(|| fs::remove_dir_all(&root));
    yard.until(|| yard.heard(&Event::Gone(id))).await;
    assert!(yard.store.state().repository(id).unwrap().missing);
    assert!(matches!(run(&repo, commit("second")).await.unwrap_err().kind, FailureKind::RepositoryGone(_)));
}

/// The fork is gone, so the service's own copy is taken. What the user has open comes along.
#[tokio::test(flavor = "multi_thread")]
async fn a_pull_request_is_checked_out_with_open_changes() {
    let yard = yard();
    let far = yard.boat("far", &[("a", "one\n"), ("b", "one\n")]);
    fs::write(far.join("a"), "theirs\n").unwrap();
    yard.git(&far, &["commit", "-q", "-a", "-m", "proposed"]);
    yard.git(&far, &["update-ref", "refs/pull/1/head", "HEAD"]);
    yard.git(&far, &["reset", "-q", "--hard", "HEAD~1"]);
    let repo = clone_of(&yard, &far).await;
    let root = yard.path("here");
    fs::write(root.join("b"), "open\n").unwrap();
    repo.refresh().await.unwrap();
    let source =
        |name: &str| PullBranch { remote: RemoteName::origin(), address: None, source: RefName::new(name).unwrap(), name: branch("pr/1") };
    done(&repo, Command::CheckOutPullRequest(source("refs/pull/1/head"), Carry::Bring)).await;
    assert_eq!(repo.branch(), Some(branch("pr/1")));
    assert_eq!(yard.git(&root, &["rev-parse", "HEAD"]), yard.git(&far, &["rev-parse", "refs/pull/1/head"]));
    assert_eq!(fs::read_to_string(root.join("a")).unwrap(), "theirs\n");
    assert_eq!(fs::read_to_string(root.join("b")).unwrap(), "open\n");
    // One that is not there changes nothing.
    let missing = PullBranch { name: branch("pr/2"), ..source("refs/pull/2/head") };
    assert!(run(&repo, Command::CheckOutPullRequest(missing, Carry::Bring)).await.is_err());
    assert_eq!(repo.branch(), Some(branch("pr/1")));
    assert_eq!(yard.git(&root, &["branch", "--list", "pr/2"]), "");
}

/// The question names the branch, and its answer counts for that one alone.
#[tokio::test(flavor = "multi_thread")]
async fn the_answer_to_two_sides_is_for_the_branch_of_the_question() {
    let yard = yard();
    let far = yard.boat("far", &[("a", "one\n")]);
    let repo = clone_of(&yard, &far).await;
    let root = yard.path("here");
    fs::write(far.join("b"), "theirs\n").unwrap();
    yard.git(&far, &["add", "b"]);
    yard.git(&far, &["commit", "-q", "-m", "theirs"]);
    fs::write(root.join("c"), "ours\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("ours")).await;
    let asked = run(&repo, Command::Pull(None)).await.unwrap();
    let Outcome::Ask(Ask::Diverged { branch: about, ahead: 1, behind: 1 }) = asked else { panic!("{asked:?}") };
    assert_eq!(about, branch("main"));

    done(&repo, Command::CreateBranch { name: branch("oar"), from: None, follow: false, switch: Some(Carry::Bring) }).await;
    let answer = || Command::PullInto(about.clone(), Pull::Merge);
    assert_eq!(run(&repo, answer()).await.unwrap_err().kind, FailureKind::ChangedMeanwhile);
    done(&repo, Command::Switch { to: Switch::Branch(about.clone()), carry: None }).await;
    done(&repo, answer()).await;
    assert!(root.join("b").exists() && root.join("c").exists());
}

/// What was pulled and then taken back here is still somebody's work at the remote: replacing it is not what the button offers. One's own is.
#[tokio::test(flavor = "multi_thread")]
async fn work_of_others_is_not_offered_to_be_replaced() {
    let yard = yard();
    let far = yard.boat("far", &[("a", "one\n")]);
    let repo = clone_of(&yard, &far).await;
    let root = yard.path("here");
    yard.git(&far, &["config", "receive.denyCurrentBranch", "updateInstead"]);
    let origin = RemoteName::origin();
    let undo_and_commit = async |name: &str| {
        let seen = ObjectId::parse(&yard.git(&root, &["rev-parse", "HEAD"])).unwrap();
        done(&repo, Command::UndoCommit(seen)).await;
        fs::write(root.join(name), "anew\n").unwrap();
        repo.refresh().await.unwrap();
        done(&repo, commit(name)).await;
    };

    fs::write(far.join("b"), "theirs\n").unwrap();
    yard.git(&far, &["add", "b"]);
    yard.git(&far, &["commit", "-q", "-m", "theirs", "--author", "Ilse Ek <ilse@boats.example>"]);
    done(&repo, Command::Pull(None)).await;
    undo_and_commit("c").await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::Pull { remote: origin.clone(), ahead: 1, behind: 1 }));

    // It stays so for a commit of ours on top of theirs, and is another thing once only ours would go.
    done(&repo, Command::PullInto(branch("main"), Pull::Rebase)).await;
    done(&repo, Command::Push { branch: branch("main"), without_hooks: false }).await;
    undo_and_commit("d").await;
    assert_eq!(repo.remote_button(), Some(RemoteButton::ForcePush { remote: origin, ahead: 1, behind: 1 }));
}

/// A clone without old contents: what an old diff needs comes when the user asks for it.
#[tokio::test(flavor = "multi_thread")]
async fn what_a_partial_clone_left_out_comes_with_a_command() {
    let yard = yard();
    let far = yard.boat("far", &[("a", "one\n")]);
    for setting in ["uploadpack.allowFilter", "uploadpack.allowAnySHA1InWant"] {
        yard.git(&far, &["config", setting, "true"]);
    }
    fs::write(far.join("a"), "two\n").unwrap();
    yard.git(&far, &["commit", "-q", "-a", "-m", "second"]);
    let address = format!("file://{}", far.display().to_string().replace('\\', "/"));
    yard.git(&far, &["clone", "-q", "--filter=blob:none", &address, "../here"]);
    let root = yard.path("here");
    let repo = yard.open(&root).await;
    done(&repo, Command::ChangeRemote(RemoteName::origin(), RemoteAddress::parse(far.to_str().unwrap()).unwrap())).await;
    let compared = Compared::Commit(repo.status().unwrap().head.commit().unwrap().clone());
    let file = Wanted::from(&repo.files(&compared).await.unwrap()[0]);
    let wish = DiffWish { look: DiffLook { view: View::Unified, tab_width: 4 }, hide_whitespace: false, anyway: false };
    assert_eq!(repo.diff(&compared, &file, wish).await.unwrap_err().kind, FailureKind::ContentMissing);
    done(&repo, Command::BringContents(compared.clone(), file.clone())).await;
    assert_eq!(repo.diff(&compared, &file, wish).await.unwrap().len(), 1);
}

/// A submodule is fetched from a folder only where the user chose a folder as the remote: a stranger's `.gitmodules` can name any.
#[tokio::test(flavor = "multi_thread")]
async fn submodules_come_with_a_command_of_their_own() {
    let yard = yard();
    let part = yard.boat("part", &[("p", "1\n")]);
    let far = yard.boat("far", &[]);
    yard.git(&far, &["submodule", "--quiet", "add", part.to_str().unwrap(), "part"]);
    yard.git(&far, &["commit", "-q", "-m", "with a part"]);
    let repo = clone_of(&yard, &far).await;
    let inside = yard.path("here").join("part/p");
    assert!(!inside.exists());
    done(&repo, Command::UpdateSubmodules).await;
    assert_eq!(fs::read_to_string(inside).unwrap().trim_end(), "1");

    let strange = yard.path("strange");
    yard.git(&far, &["clone", "-q", ".", strange.to_str().unwrap()]);
    let repo = yard.open(&strange).await;
    assert!(run(&repo, Command::UpdateSubmodules).await.is_err());
    assert!(!strange.join("part/p").exists());
}

/// Else an old submodule would look like a change of the user after each pull, and the next commit would take it back for everybody.
#[tokio::test(flavor = "multi_thread")]
async fn submodules_go_along_to_what_is_checked_out() {
    let yard = yard();
    let part = yard.boat("part", &[("p", "1\n")]);
    let far = yard.boat("far", &[]);
    yard.git(&far, &["submodule", "--quiet", "add", part.to_str().unwrap(), "part"]);
    yard.git(&far, &["commit", "-q", "-m", "with a part"]);
    let repo = clone_of(&yard, &far).await;
    done(&repo, Command::UpdateSubmodules).await;
    let inside = yard.path("here").join("part");
    let holds = || fs::read_to_string(inside.join("p")).unwrap().trim_end().to_owned();
    let newer = |text: &str| {
        fs::write(part.join("p"), text).unwrap();
        yard.git(&part, &["commit", "-q", "-a", "-m", text]);
        yard.git(&far.join("part"), &["pull", "-q"]);
        yard.git(&far, &["commit", "-q", "-a", "-m", text]);
    };

    // Its commit is not here: it stays, and that is told.
    newer("2");
    let told = done(&repo, Command::Pull(None)).await;
    assert!(told.notes.iter().any(|note| note.text.contains("part") && note.failure.is_some()), "{told:?}");
    assert_eq!(holds(), "1");
    done(&repo, Command::UpdateSubmodules).await;
    assert_eq!(holds(), "2");

    newer("3");
    yard.git(&inside, &["fetch", "-q"]);
    let told = done(&repo, Command::Pull(None)).await;
    assert!(told.notes.is_empty(), "{told:?}");
    assert_eq!(holds(), "3");
    assert!(repo.status().unwrap().is_clean());
    done(&repo, Command::TakeBack(told.undo.unwrap())).await;
    assert_eq!(holds(), "2");
    done(&repo, Command::Pull(None)).await;
    assert_eq!(holds(), "3");

    // Where the user took it, it stays. Commits that are on no branch are not left behind without a word.
    fs::write(inside.join("p"), "mine\n").unwrap();
    yard.git(&inside, &["commit", "-q", "-a", "-m", "mine"]);
    newer("4");
    yard.git(&inside, &["fetch", "-q"]);
    done(&repo, Command::Pull(None)).await;
    assert_eq!(holds(), "mine");
    let refused = run(&repo, Command::UpdateSubmodules).await.unwrap_err();
    assert!(refused.details.contains("no branch in part"), "{refused:?}");
    assert_eq!(holds(), "mine");
    yard.git(&inside, &["branch", "own"]);
    done(&repo, Command::UpdateSubmodules).await;
    assert_eq!(holds(), "4");
}

/// Git LFS is a program of its own, which the tests on Linux need (`.github/workflows/ci.yml` installs it). Elsewhere it may be missing, and then that is what is said.
fn is_without_lfs(ended: &Result<Outcome, Failure>) -> bool {
    !cfg!(target_os = "linux") && matches!(ended, Err(failure) if failure.kind == FailureKind::LfsMissing)
}

#[tokio::test(flavor = "multi_thread")]
async fn large_files_are_kept_by_git_lfs_from_then_on() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let repo = yard.open(&root).await;
    let keep = Command::TrackLargeFiles { what: vec![Ignored::Ending("psd".into())], files: vec![path("sail.psd")] };
    let ended = run(&repo, keep).await;
    if is_without_lfs(&ended) {
        assert!(!root.join(".gitattributes").exists());
        return;
    }
    assert_eq!(ended.unwrap(), Outcome::Done(Done::default()));
    assert!(fs::read_to_string(root.join(".gitattributes")).unwrap().contains("*.psd filter=lfs"));
    fs::write(root.join("sail.psd"), "a picture\n").unwrap();
    repo.refresh().await.unwrap();
    assert!(repo.status().unwrap().changes.iter().any(|change| change.path == path("sail.psd")));
    done(&repo, commit("a sail")).await;
    assert!(yard.git(&root, &["cat-file", "-p", "HEAD:sail.psd"]).starts_with("version https://git-lfs"));
    assert_eq!(fs::read_to_string(root.join("sail.psd")).unwrap(), "a picture\n");
}

/// A file of which only lines were chosen is out of the next commit, and the user hears of it, as of the files that are committed already.
#[tokio::test(flavor = "multi_thread")]
async fn what_git_lfs_takes_over_is_told() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a.csv", "1\n2\n3\n"), ("b.csv", "1\n"), ("c", "1\n")]);
    // Git compares the contents of files that are as new as its index. This one is older, as after a day of work.
    let old = fs::File::options().write(true).open(root.join("b.csv")).unwrap();
    old.set_modified(std::time::SystemTime::now() - std::time::Duration::from_hours(24)).unwrap();
    yard.git(&root, &["update-index", "--refresh"]);
    fs::write(root.join("a.csv"), "one\n2\nthree\n").unwrap();
    let repo = yard.open(&root).await;
    let wanted = Wanted::from(&repo.status().unwrap().changes[0]);
    let wish = DiffWish { look: DiffLook { view: View::Unified, tab_width: 4 }, hide_whitespace: false, anyway: false };
    let diff = repo.diff(&Compared::WorkingTree, &wanted, wish).await.unwrap().remove(0);
    let place = diff.window(0, 20).into_iter().find_map(|row| match row {
        DiffRow::Line(cell) if cell.text == "three" => cell.place,
        _ => None,
    });
    let (hunk, line) = place.unwrap();
    repo.choose_lines(&diff, hunk, &[line], false);
    let keep = Command::TrackLargeFiles { what: vec![Ignored::Ending("csv".into())], files: vec![path("a.csv")] };
    let ended = run(&repo, keep).await;
    if is_without_lfs(&ended) {
        return;
    }
    let Outcome::Done(told) = ended.unwrap() else { panic!("there is nothing to ask") };
    assert!(told.words.starts_with("1 other file "), "{told:?}");
    assert!(matches!(told.notes.as_slice(), [note] if note.text.contains("lines of a.csv were chosen")), "{told:?}");
    repo.refresh().await.unwrap();
    done(&repo, commit("attributes")).await;
    assert_eq!(yard.git(&root, &["show", "--format=", "--name-only", "HEAD"]), ".gitattributes");
    repo.choose(&[path("a.csv")], true);
    done(&repo, commit("the whole chart")).await;
    assert!(yard.git(&root, &["cat-file", "-p", "HEAD:a.csv"]).starts_with("version https://git-lfs"));
}

/// The user's `push.followTags` is for branches: it takes no other tag along. Without hooks none of them runs for the tags either.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn the_named_tags_are_sent_and_no_others_with_hooks_or_without() {
    let yard = yard();
    yard.configure("[push]\n\tfollowTags = true\n");
    let far = yard.boat("far", &[("a", "one\n")]);
    let root = yard.boat("lamp", &[("a", "two\n")]);
    for tag in ["v1", "v2", "v3", "v4"] {
        yard.git(&root, &["tag", "-a", "-m", "a light", tag]);
    }
    let (ran, shut) = (yard.path("ran"), yard.path("shut"));
    common::hook(&root, "pre-push", &format!("echo x >> '{}'\ntest ! -e '{}'", ran.display(), shut.display()));
    let repo = yard.open(&root).await;
    done(&repo, Command::AddRemote(RemoteName::origin(), RemoteAddress::parse(far.to_str().unwrap()).unwrap())).await;
    let before = yard.git(&far, &["for-each-ref", "--format=%(refname)", "refs/heads"]);
    let there = || yard.git(&far, &["tag", "--list"]).lines().map(str::to_owned).collect::<Vec<_>>();
    let times = || fs::read_to_string(&ran).unwrap_or_default().lines().count();
    let push = |names: &[&str], hooks| {
        let tags = names.iter().map(|name| TagName::new(*name).unwrap()).collect();
        Command::PushTags { remote: RemoteName::origin(), tags, hooks }
    };

    done(&repo, push(&["v1", "v3"], true)).await;
    assert_eq!((there(), times()), (vec!["v1".to_owned(), "v3".to_owned()], 1));
    fs::write(&shut, "").unwrap();
    let refused = run(&repo, push(&["v2"], true)).await.unwrap_err();
    assert_eq!(refused.kind, FailureKind::Hook("pre-push".into()));
    assert_eq!((there().len(), times()), (2, 2));
    done(&repo, push(&["v2"], false)).await;
    assert_eq!((there(), times()), (["v1", "v2", "v3"].map(str::to_owned).to_vec(), 2));
    assert_eq!(yard.git(&far, &["for-each-ref", "--format=%(refname)", "refs/heads"]), before, "no branch goes along");
}

/// Names come from strangers: one is a single argument, whatever is in it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread")]
async fn a_program_of_the_users_own_gets_the_path_as_one_argument() {
    use asya_for_git_store::{OwnProgram, Program};

    let yard = yard();
    let root = yard.boat("lamp; touch x $(id)", &[("a b", "one\n")]);
    let (program, got) = (yard.path("editor"), yard.path("got"));
    let script = format!("#!/bin/sh\nprintf '%s\\n' \"$#\" \"$@\" > '{0}.new'\nmv '{0}.new' '{0}'\n", got.display());
    fs::write(&program, script).unwrap();
    common::can_run(&program);
    let own = |program: &Path| Some(Program::Own(OwnProgram::new(program, "--new \"%TARGET_PATH%\"")));
    yard.store.change_settings(|settings| {
        settings.integrations.editor = own(&program);
        settings.integrations.terminal = own(&yard.path("nothing"));
    });
    let file = root.join("a b");
    yard.core.open_in_editor(&file, None).await.unwrap();
    yard.until(|| got.exists()).await;
    assert_eq!(fs::read_to_string(&got).unwrap(), format!("2\n--new\n{}\n", file.display()));
    assert!(yard.core.open_in_editor(&root.join("gone"), None).await.is_err());
    assert!(yard.core.open_in_terminal(&root).await.is_err(), "there is no such program");
}

/// What the app asks around a push of a branch, with a private remote beside the public one.
#[tokio::test(flavor = "multi_thread")]
async fn a_tag_is_judged_by_what_was_sent_and_by_the_remote_it_goes_to() {
    let yard = yard();
    let far = yard.boat("far", &[]);
    let root = yard.boat("lamp", &[("a", "one\n")]);
    yard.git(&root, &["remote", "add", "origin", far.to_str().unwrap()]);
    yard.git(&root, &["remote", "add", "private", far.to_str().unwrap()]);
    yard.git(&root, &["checkout", "-q", "-b", "bow"]);
    yard.git(&root, &["tag", "-a", "-m", "a light", "v1"]);
    let repo = yard.open(&root).await;
    assert_eq!(repo.remote().unwrap().name, RemoteName::origin());
    repo.use_folder();
    let id = |name: &str| ObjectId::parse(&yard.git(&root, &["rev-parse", name])).unwrap();
    let origin = RemoteName::origin();
    assert_eq!(repo.count_beyond(&origin, &[id("v1")]).await.unwrap(), 1);

    let tip = repo.tip_of(&branch("bow")).await.unwrap().unwrap();
    assert_eq!((&tip, repo.tip_of(&branch("gone")).await.unwrap()), (&id("HEAD"), None));
    done(&repo, Command::Publish(origin.clone(), branch("bow"))).await;
    // The branch goes on after the push, and the tag on that commit was not sent with it.
    yard.git(&root, &["commit", "-q", "--allow-empty", "-m", "second"]);
    yard.git(&root, &["tag", "later"]);
    yard.git(&root, &["update-ref", "refs/remotes/private/secret", "HEAD"]);
    assert_eq!(repo.tags_in(&tip).await.unwrap(), [TagName::new("v1").unwrap()]);
    let both = [id("v1"), id("later")];
    assert_eq!(repo.count_beyond(&origin, &both).await.unwrap(), 1, "the private remote makes nothing public");
    assert_eq!(repo.count_beyond(&RemoteName::new("private").unwrap(), &both).await.unwrap(), 0);
}
