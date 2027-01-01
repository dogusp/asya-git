//! Work as it goes over a day, through all parts at once: real git, a remote in a folder, and a second git that does things in a terminal meanwhile.
//! Whatever happens, no content and no commit is lost.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    collections::BTreeSet,
    fs,
    path::{Path, PathBuf},
};

use asya_for_git_core::{
    Ask, Carry, ChangeFilter, CloneRequest, Command, Compared, DiffLook, DiffRow, DiffView, DiffWish, Outcome, Pull, Repo, Switch, Tick,
    View, Wanted,
};
#[cfg(target_os = "linux")]
use asya_for_git_model::RepoPath;
use asya_for_git_model::{FailureKind, RemoteAddress};
use common::{Yard, branch, commit, done, path, run, yard};
use tokio_util::sync::CancellationToken;

const WISH: DiffWish = DiffWish { look: DiffLook { view: View::Unified, tab_width: 4 }, hide_whitespace: false, anyway: false };

/// Every commit that was ever seen. Each has to be held by a branch, a tag or a ref of ours for good: a reflog alone runs out.
#[derive(Default)]
struct Seen(BTreeSet<String>);

impl Seen {
    fn look(&mut self, yard: &Yard, root: &Path) {
        // The notes the app keeps about its operations are commits as well. They come and go, and what they hold is looked at here.
        let all = yard.git(root, &["log", "--all", "HEAD", "--format=%H %s"]);
        let of_others = all.lines().filter_map(|line| line.split_once(' ')).filter(|(_, title)| !title.starts_with("asya-for-git: "));
        let now: BTreeSet<_> = of_others.map(|(id, _)| id.to_owned()).collect();
        let lost: Vec<_> = self.0.difference(&now).map(|id| yard.git(root, &["log", "-1", "--format=%H %an: %s", id])).collect();
        assert!(lost.is_empty(), "nothing holds these any more: {lost:?}");
        self.0 = now;
    }
}

async fn view(repo: &Repo, name: &str) -> DiffView {
    let status = repo.status().unwrap();
    let wanted = Wanted::from(status.changes.iter().find(|change| change.path == path(name)).unwrap());
    repo.diff(&Compared::WorkingTree, &wanted, WISH).await.unwrap().remove(0)
}

fn read(file: impl AsRef<Path>) -> String {
    fs::read_to_string(file).unwrap()
}

/// What somebody does in a terminal beside us: a commit on a branch of its own, and a file that nobody asked about.
fn in_the_terminal(yard: &Yard, root: &Path, step: usize) {
    let made = yard.git(root, &["commit-tree", "-p", "HEAD", "-m", &format!("by hand {step}"), "HEAD^{tree}"]);
    yard.git(root, &["branch", &format!("by-hand-{step}"), &made]);
    fs::write(root.join(format!("note-{step}")), format!("note {step}\n")).unwrap();
}

/// A remote with one commit, and two clones of it: one of the app, one of somebody else.
async fn shared(yard: &Yard) -> (PathBuf, PathBuf, PathBuf, Repo) {
    let first = yard.boat("first", &[("hull", "1\n2\n3\n")]);
    let (hub, other, here) = (yard.path("hub"), yard.path("other"), yard.path("here"));
    yard.git(&first, &["clone", "-q", "--bare", ".", hub.to_str().unwrap()]);
    yard.git(&first, &["clone", "-q", hub.to_str().unwrap(), other.to_str().unwrap()]);
    let address = RemoteAddress::parse(hub.to_str().unwrap()).unwrap();
    let request = CloneRequest { address, folder: here.clone(), branch: None, submodules: false };
    yard.core.clone_repository(1, request, None, CancellationToken::new()).await.unwrap();
    let repo = yard.open(&here).await;
    (hub, other, here, repo)
}

/// Clone, commit a part of a file, leave `.env` out, pull into a conflict, solve it, push. The terminal is busy before every step.
#[tokio::test(flavor = "multi_thread")]
async fn a_day_of_work_loses_nothing() {
    let yard = yard();
    let (hub, other, here, repo) = shared(&yard).await;
    let mut seen = Seen::default();
    seen.look(&yard, &here);

    // A part of a file goes into a commit, and the secret does not.
    fs::write(here.join("hull"), "1\nkeep\n2\nleave\n3\n").unwrap();
    fs::write(here.join(".env"), "KEY=made-up\n").unwrap();
    repo.refresh().await.unwrap();
    repo.choose(&[path(".env")], false);
    let diff = view(&repo, "hull").await;
    let (hunk, line) = diff
        .window(0, diff.count())
        .into_iter()
        .find_map(|row| match row {
            DiffRow::Line(cell) if cell.text == "leave" => cell.place,
            _ => None,
        })
        .unwrap();
    repo.choose_lines(&diff, hunk, &[line], false);
    in_the_terminal(&yard, &here, 1);
    done(&repo, commit("Keep")).await;
    seen.look(&yard, &here);
    assert_eq!(yard.git(&here, &["show", "HEAD:hull"]), "1\nkeep\n2\n3");
    assert_eq!(read(here.join("hull")), "1\nkeep\n2\nleave\n3\n");

    // Somebody else changes the same place. What is not committed yet is not written over by the pull.
    fs::write(other.join("hull"), "1\nkeel\n2\n3\n").unwrap();
    yard.git(&other, &["commit", "-qam", "Keel"]);
    yard.git(&other, &["push", "-q"]);
    in_the_terminal(&yard, &here, 2);
    repo.refresh().await.unwrap();
    let pulled = run(&repo, Command::Pull(Some(Pull::Merge))).await;
    assert!(!matches!(pulled, Ok(Outcome::Done(_))), "{pulled:?}");
    assert!(repo.waiting().is_none());
    assert_eq!(read(here.join("hull")), "1\nkeep\n2\nleave\n3\n");
    seen.look(&yard, &here);

    // So the rest is committed first, and `.env` stays out without being asked about again.
    repo.choose(&[path("hull")], true);
    done(&repo, commit("Leave")).await;
    in_the_terminal(&yard, &here, 3);
    repo.refresh().await.unwrap();
    let answer = run(&repo, Command::Pull(Some(Pull::Merge))).await.unwrap();
    let Outcome::Ask(Ask::Solve { conflicts, .. }) = answer else { panic!("{answer:?}") };
    assert_eq!(conflicts, [path("hull")]);
    seen.look(&yard, &here);

    // It is solved in the terminal, and goes on here.
    fs::write(here.join("hull"), "1\nkeel\nkeep\n2\nleave\n3\n").unwrap();
    yard.git(&here, &["add", "hull"]);
    repo.refresh().await.unwrap();
    assert_eq!(repo.status().unwrap().conflicts().count(), 0);
    let waiting = repo.waiting().unwrap();
    let ended = done(&repo, Command::GoOn { waiting, message: None, without_hooks: false }).await;
    assert_eq!(ended.words, "Merged into main.");
    assert!(repo.waiting().is_none());
    seen.look(&yard, &here);

    in_the_terminal(&yard, &here, 4);
    done(&repo, Command::Push { branch: branch("main"), without_hooks: false }).await;
    assert_eq!(yard.git(&hub, &["rev-parse", "main"]), yard.git(&here, &["rev-parse", "HEAD"]));
    assert_eq!(yard.git(&hub, &["show", "main:hull"]), "1\nkeel\nkeep\n2\nleave\n3");

    // The commits of both are at the remote, the secret is nowhere but on the disk, and all notes are still there.
    let summaries = yard.git(&hub, &["log", "--format=%s", "main"]);
    for summary in ["Keep", "Leave", "Keel", "first"] {
        assert!(summaries.lines().any(|line| line == summary), "{summaries}");
    }
    assert!(!yard.git(&here, &["log", "--all", "--format=", "--name-only", "-m"]).lines().any(|name| name == ".env"));
    assert_eq!(read(here.join(".env")), "KEY=made-up\n");
    for step in 1..=4 {
        assert_eq!(read(here.join(format!("note-{step}"))), format!("note {step}\n"));
    }
    seen.look(&yard, &here);
}

/// Two windows onto one repository. Both write at the same moment, and one sees what the other did.
#[tokio::test(flavor = "multi_thread")]
async fn two_worktrees_are_open_at_once() {
    let yard = yard();
    let root = yard.boat("lamp", &[("a", "one\n")]);
    let linked = yard.path("oar");
    yard.git(&root, &["worktree", "add", "-q", "-b", "oar", linked.to_str().unwrap()]);
    let (main, oar) = (yard.open(&root).await, yard.open(&linked).await);
    assert_eq!((main.branch(), oar.branch()), (Some(branch("main")), Some(branch("oar"))));
    fs::write(root.join("a"), "main\n").unwrap();
    fs::write(linked.join("a"), "oar\n").unwrap();
    let (one, two) = tokio::join!(main.refresh(), oar.refresh());
    one.unwrap();
    two.unwrap();
    let (one, two) = tokio::join!(run(&main, commit("On main")), run(&oar, commit("On oar")));
    one.unwrap();
    two.unwrap();
    assert_eq!(yard.git(&root, &["log", "--format=%s", "main"]), "On main\nfirst");
    assert_eq!(yard.git(&root, &["log", "--format=%s", "oar"]), "On oar\nfirst");
    assert_eq!((read(root.join("a")), read(linked.join("a"))), ("main\n".into(), "oar\n".into()));
    assert!(main.status().unwrap().is_clean() && oar.status().unwrap().is_clean());

    // The branch of the other one can't be taken from under it.
    let take = Command::Switch { to: Switch::Branch(branch("oar")), carry: Some(Carry::Bring) };
    let failure = run(&main, take).await.unwrap_err();
    assert!(matches!(failure.kind, FailureKind::BranchElsewhere(_)), "{failure:?}");
    assert_eq!(main.branch(), Some(branch("main")));
    assert_eq!(main.worktrees().await.unwrap().len(), 2);
}

/// None of these names is an option, a pattern or two names. macOS and Windows don't have all of them.
#[cfg(target_os = "linux")]
#[tokio::test(flavor = "multi_thread")]
async fn strange_names_are_only_names() {
    use std::{ffi::OsStr, os::unix::ffi::OsStrExt as _};
    let names: [&[u8]; 8] = [b" space ", b"-f", b"--all", b"new\nline", b"caf\xe9", b":(top)x", b"*", b"\"quoted\""];
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    let file = |name: &[u8]| root.join(OsStr::from_bytes(name));
    let repo_path = |name: &[u8]| RepoPath::new(name).unwrap();
    for name in names {
        fs::write(file(name), "one\n").unwrap();
    }
    let repo = yard.open(&root).await;
    assert_eq!(repo.changes(&ChangeFilter::default()).unwrap().count(), names.len());
    done(&repo, commit("All")).await;
    assert!(repo.status().unwrap().is_clean());
    for name in names {
        fs::write(file(name), "two\n").unwrap();
    }
    repo.refresh().await.unwrap();

    // Each goes alone: `*` is not all of them, and `--all` is no option.
    for discarded in [b"*".as_slice(), b"--all", b":(top)x"] {
        done(&repo, Command::Discard(vec![repo_path(discarded)])).await;
        assert_eq!(read(file(discarded)), "one\n");
    }
    assert_eq!(repo.status().unwrap().changes.len(), names.len() - 3);
    let kept: Vec<_> = fs::read_dir(yard.path("trash")).unwrap().map(|entry| read(entry.unwrap().path())).collect();
    assert_eq!(kept, ["two\n"; 3], "what was discarded is in the trash");

    // One is committed alone, and the others are still changed.
    repo.choose_all(false);
    repo.choose(&[repo_path(b"new\nline")], true);
    done(&repo, commit("One")).await;
    assert_eq!(yard.git(&root, &["show", "--format=", "--name-only", "-z"]).trim_end_matches('\0'), "new\nline");
    for name in [b" space ".as_slice(), b"-f", b"caf\xe9", b"\"quoted\""] {
        assert_eq!(read(file(name)), "two\n");
    }
}

/// From nothing to the first commit and back to nothing, with the file still there.
#[tokio::test(flavor = "multi_thread")]
async fn an_empty_repository_gets_its_first_commit_and_gives_it_back() {
    let yard = yard();
    let root = yard.path("lamp");
    fs::create_dir(&root).unwrap();
    yard.git(&root, &["init", "-q"]);
    let repo = yard.open(&root).await;
    assert!(repo.status().unwrap().head.commit().is_none());
    fs::write(root.join("a"), "one\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("Begin")).await;
    let first = repo.status().unwrap().head.commit().unwrap().clone();
    done(&repo, Command::UndoCommit(first.clone())).await;
    assert!(repo.status().unwrap().head.commit().is_none());
    assert_eq!(read(root.join("a")), "one\n");
    assert_eq!(repo.draft().unwrap().summary, "Begin");
    assert!(yard.git(&root, &["rev-list", "--all"]).contains(first.as_str()), "it is kept all the same");
}

/// Longer ids are no other kind of repository: commit, branch and the way back work.
#[tokio::test(flavor = "multi_thread")]
async fn a_repository_with_sha256_works_as_any_other() {
    let yard = yard();
    let root = yard.path("lamp");
    fs::create_dir(&root).unwrap();
    yard.git(&root, &["init", "-q", "--object-format=sha256"]);
    fs::write(root.join("a"), "one\n").unwrap();
    yard.git(&root, &["add", "a"]);
    yard.git(&root, &["commit", "-q", "-m", "first"]);
    let repo = yard.open(&root).await;
    assert_eq!(repo.status().unwrap().head.commit().unwrap().as_str().len(), 64);
    fs::write(root.join("a"), "two\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("second")).await;
    done(&repo, Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch: Some(Carry::Bring) }).await;
    assert_eq!(yard.git(&root, &["log", "--format=%s", "bow"]), "second\nfirst");
}

/// The history ends early, and a commit and a push go on from there.
#[tokio::test(flavor = "multi_thread")]
async fn a_shallow_clone_commits_and_pushes() {
    let yard = yard();
    let (hub, other, ..) = shared(&yard).await;
    fs::write(other.join("hull"), "2\n").unwrap();
    yard.git(&other, &["commit", "-qam", "Second"]);
    yard.git(&other, &["push", "-q"]);
    // git takes `--depth` only for an address, not for a plain folder.
    let (from, root) = (format!("file://{}", hub.display()), yard.path("shallow"));
    yard.git(&hub, &["clone", "-q", "--depth=1", &from, root.to_str().unwrap()]);
    assert_eq!(yard.git(&root, &["rev-list", "--count", "HEAD"]), "1");
    // The app reaches a folder only if the user gave its address here.
    yard.git(&root, &["remote", "remove", "origin"]);
    let repo = yard.open(&root).await;
    let origin = asya_for_git_model::RemoteName::origin();
    done(&repo, Command::AddRemote(origin.clone(), RemoteAddress::parse(hub.to_str().unwrap()).unwrap())).await;
    done(&repo, Command::CreateBranch { name: branch("bow"), from: None, follow: false, switch: Some(Carry::Bring) }).await;
    fs::write(root.join("hull"), "3\n").unwrap();
    repo.refresh().await.unwrap();
    done(&repo, commit("Third")).await;
    done(&repo, Command::Publish(origin, branch("bow"))).await;
    assert_eq!(yard.git(&hub, &["log", "--format=%s", "bow"]), "Third\nSecond\nfirst");
}

/// It has no files to work on, so it is told and does not come into the list.
#[tokio::test(flavor = "multi_thread")]
async fn a_bare_repository_is_told_and_not_listed() {
    let yard = yard();
    let bare = yard.path("bare");
    fs::create_dir(&bare).unwrap();
    yard.git(&bare, &["init", "-q", "--bare"]);
    let failure = yard.core.add(&bare).await.unwrap_err();
    assert!(failure.details.contains("bare"), "{failure:?}");
    assert!(yard.core.repositories("").is_empty());
}

/// Many files at once: all are listed, one is found, and the commit has all but the one that was left out.
#[tokio::test(flavor = "multi_thread")]
async fn many_files_go_into_one_commit() {
    const MANY: usize = 2_000;
    let yard = yard();
    let root = yard.boat("lamp", &[]);
    for number in 0..MANY {
        fs::write(root.join(format!("plank-{number}")), "wood\n").unwrap();
    }
    let repo = yard.open(&root).await;
    repo.choose(&[path("plank-7")], false);
    let changes = repo.changes(&ChangeFilter::default()).unwrap();
    assert_eq!((changes.count(), changes.chosen(), changes.tick_all()), (MANY, MANY - 1, Tick::Some));
    done(&repo, commit("Planks")).await;
    assert_eq!(yard.git(&root, &["ls-tree", "--name-only", "HEAD"]).lines().count(), MANY - 1);
    let left = repo.status().unwrap();
    assert_eq!(left.changes.iter().map(|change| change.path.clone()).collect::<Vec<_>>(), [path("plank-7")]);
}
