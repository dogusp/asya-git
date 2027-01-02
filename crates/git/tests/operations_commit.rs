//! Commits, their undoing, and discarding: nothing gets lost on the way.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{fs, path::PathBuf, pin::Pin};

use asya_for_git_git::{CommitRequest, Control, Gone, Part, Picked, Takes, Trashed, UndoState, Wanted};
use asya_for_git_model::{ChangeKind, FailureKind};
use common::{Harbour, PATTERN, changes, chosen, commit, contents, kind, no_trash, path, read, request, status, trash};

#[tokio::test]
async fn only_what_was_chosen_goes_in() {
    let new = &*format!("-new {PATTERN}");
    for format in ["sha1", "sha256"] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[&format!("--object-format={format}")]);
        for name in ["one", "two", "gone", "old name"] {
            boat.write(name, format!("{name}\n1\n2\n3\n"));
        }
        let first = boat.commit("One");
        boat.write("one", "changed\n");
        boat.write("two", "staged\n");
        boat.git(&["add", "two"]);
        boat.write("two", "staged and more\n");
        fs::remove_file(boat.root.join("gone")).unwrap();
        fs::rename(boat.root.join("old name"), boat.root.join(new)).unwrap();
        boat.git(&["add", "-A", "--", "old name", &format!("./{new}")]);
        let repository = harbour.open(&boat).await;
        let done = commit(&repository, "Two\nlines", &["one", "gone", new]).await.unwrap();
        assert_eq!((boat.id("HEAD"), done.index_behind), (done.id, None));
        assert_eq!(boat.git(&["log", "-1", "--format=%s"]), "Two lines");
        assert_eq!(boat.git(&["show", "--no-renames", "--name-status", "--format="]), format!("A\t{new}\nD\tgone\nD\told name\nM\tone"));
        // What was staged of another file is as it was.
        assert_eq!((boat.git(&["show", ":two"]), read(&boat, "two").as_str()), ("staged".into(), "staged and more\n"));
        assert_eq!(status(&repository).await.changes.len(), 1);

        repository.take_back(done.undo, &Control::default()).await.unwrap();
        assert_eq!((boat.id("HEAD"), read(&boat, "one").as_str()), (first, "changed\n"));
        assert_eq!(boat.git(&["diff", "--cached", "--name-only", "--no-renames"]), format!("{new}\nold name\ntwo"));
    }
}

#[tokio::test]
async fn chosen_lines_go_in_alone_and_only_as_they_were_seen() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n2\n3\n");
    boat.commit("One");
    boat.write("a", "1\nx\n2\n3\ny\n");
    let repository = harbour.open(&boat).await;
    let change = changes(&repository, &["a"]).await.remove(0);
    let part = chosen(&repository, &change, &["x"]).await;
    let mut wanted = request(&repository, "Two", &[]).await;
    wanted.files = vec![Picked { file: Wanted::from(&change), part: Part::Lines(vec![part]) }];

    boat.write("a", "1\nx\n2\n3\ny\nz\n");
    assert_eq!(kind(repository.commit(&wanted, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!(read(&boat, "a"), "1\nx\n2\n3\ny\nz\n");

    boat.write("a", "1\nx\n2\n3\ny\n");
    repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!((boat.git(&["show", "HEAD:a"]), read(&boat, "a").as_str()), ("1\nx\n2\n3".into(), "1\nx\n2\n3\ny\n"));
    assert_eq!(boat.git(&["diff", "--cached", "--name-only"]), "");
}

/// A list from a stranger can name what is no file of the repository here. That says nothing about one that is there.
#[tokio::test]
async fn a_name_without_a_place_is_no_deleted_file() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let mut wanted = request(&repository, "Two", &["a"]).await;
    let file = Wanted { path: path(".git/config"), from: None, kind: ChangeKind::Modified, untracked: false };
    wanted.files.push(Picked { file, part: Part::Whole });
    assert_eq!(kind(repository.commit(&wanted, &Control::default()).await), FailureKind::NoSuchName(path(".git/config")));
    assert_eq!((boat.id("HEAD"), boat.git(&["diff", "--cached", "--name-only"])), (first, String::new()));
}

/// Nobody sees this name, and every system can have it.
#[tokio::test]
async fn a_file_with_a_name_that_is_not_seen_is_committed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let name = "\u{202e}";
    boat.write(name, "1\n");
    boat.commit("One");
    boat.write(name, "2\n");
    let repository = harbour.open(&boat).await;
    commit(&repository, "Two", &[name]).await.unwrap();
    assert_eq!(boat.git(&["show", &format!("HEAD:{name}")]), "2");
}

/// Somebody else took the right to look into the folder away after the list was read. The file is still there.
#[cfg(unix)]
#[tokio::test]
async fn a_file_that_nobody_may_look_at_is_no_deleted_file() {
    use std::os::unix::fs::PermissionsExt as _;
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("sails/a", "1\n");
    let first = boat.commit("One");
    boat.write("sails/a", "2\n");
    let repository = harbour.open(&boat).await;
    let wanted = request(&repository, "Two", &["sails/a"]).await;
    let folder = boat.root.join("sails");
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000)).unwrap();
    // Root may look everywhere.
    let may_look = folder.join("a").symlink_metadata().is_ok();
    let answer = repository.commit(&wanted, &Control::default()).await;
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o755)).unwrap();
    if !may_look {
        assert!(matches!(kind(answer), FailureKind::AccessDenied(_)));
        assert_eq!((boat.id("HEAD"), boat.git(&["ls-files"])), (first, "sails/a".into()));
    }
}

/// A repository from another system. `aux.c` is a device here, so git calls it deleted, and that was not the user.
#[cfg(windows)]
#[tokio::test]
async fn a_name_that_windows_can_not_have_is_deleted_only_on_purpose() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    let loose = ["-c", "core.protectNTFS=false"];
    let id = boat.git(&["rev-parse", "HEAD:a"]);
    boat.git(&[&loose[..], &["update-index", "--add", "--cacheinfo", &format!("100644,{id},aux.c")]].concat());
    boat.git(&[&loose[..], &["commit", "-q", "-m", "Two"]].concat());
    boat.write("a", "2\n");
    let second = boat.id("HEAD");
    let repository = harbour.open(&boat).await;
    let file = Wanted { path: path("aux.c"), from: None, kind: ChangeKind::Deleted, untracked: false };
    let mut wanted = request(&repository, "Three", &["a"]).await;
    wanted.files.push(Picked { file: file.clone(), part: Part::Whole });
    assert_eq!(kind(repository.commit(&wanted, &Control::default()).await), FailureKind::NoSuchName(path("aux.c")));
    assert_eq!(boat.id("HEAD"), second);
    // Without it the rest goes in, and it stays.
    commit(&repository, "Three", &["a"]).await.unwrap();
    assert_eq!(boat.git(&["ls-tree", "--name-only", "HEAD"]), "a\naux.c");
    // What is read into the user's index has it too.
    repository.reset(&second, &boat.id("HEAD"), asya_for_git_git::ResetKind::Mixed, &Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD"), boat.git(&["ls-files"])), (second, "a\naux.c".to_owned()));
    commit(&repository, "Three, again", &["a"]).await.unwrap();
    boat.git(&["rm", "-q", "--cached", "aux.c"]);
    commit(&repository, "Four", &["aux.c"]).await.unwrap();
    assert_eq!(boat.git(&["ls-tree", "--name-only", "HEAD"]), "a");
}

#[tokio::test]
async fn the_first_commit_amend_and_empty_ones() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let repository = harbour.open(&boat).await;
    assert_eq!(kind(commit(&repository, "Nothing", &[]).await), FailureKind::NothingToCommit);
    let first = commit(&repository, "One", &["a"]).await.unwrap();
    let mut wanted = CommitRequest { amend: true, sign_off: true, ..request(&repository, "One, again", &[]).await };
    let amended = repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!(boat.git(&["log", "--format=%B"]), "One, again\n\nSigned-off-by: Mara <mara@boats.example>");
    // Somebody who saw the old one does not change the new one.
    assert_eq!(kind(repository.commit(&wanted, &Control::default()).await), FailureKind::ChangedMeanwhile);
    repository.take_back(amended.undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD"), first.id);

    wanted = CommitRequest { empty: true, ..request(&repository, "Empty", &[]).await };
    let empty = repository.commit(&wanted, &Control::default()).await.unwrap();
    repository.undo_commit(wanted.on.as_ref(), &empty.id, &Control::default()).await.unwrap();
    let undo = repository.undo_commit(wanted.on.as_ref(), &first.id, &Control::default()).await.unwrap();
    assert!(status(&repository).await.head.commit().is_none());
    assert_eq!(read(&boat, "a"), "1\n");
    repository.take_back(undo, &Control::default()).await.unwrap();
    assert_eq!(boat.id("HEAD"), first.id);
}

/// Two branches at one commit: the commit alone does not say which one the user saw.
#[tokio::test]
async fn a_commit_goes_only_to_the_branch_that_was_seen() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let wanted = request(&repository, "Two", &["a"]).await;
    let amend = CommitRequest { amend: true, ..wanted.clone() };
    for others in [&["checkout", "-q", "side"][..], &["checkout", "-q", "--detach"]] {
        boat.git(others);
        for wanted in [&wanted, &amend] {
            assert_eq!(kind(repository.commit(wanted, &Control::default()).await), FailureKind::ChangedMeanwhile, "{others:?}");
        }
        let undone = repository.undo_commit(wanted.on.as_ref(), &first, &Control::default()).await;
        assert_eq!(kind(undone), FailureKind::ChangedMeanwhile, "{others:?}");
        assert_eq!((boat.id("HEAD"), boat.id("side"), boat.id("main")), (first.clone(), first.clone(), first.clone()));
    }
    assert_eq!((repository.undos().await.unwrap(), read(&boat, "a").as_str()), (vec![], "2\n"));

    // None was seen, and one is there now.
    let detached = request(&repository, "Two", &["a"]).await;
    boat.git(&["checkout", "-q", "main"]);
    assert_eq!(kind(repository.commit(&detached, &Control::default()).await), FailureKind::ChangedMeanwhile);
    repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!((boat.id("main~1"), boat.id("side")), (first.clone(), first));
}

/// The look before is long over when a slow hook ends.
#[cfg(unix)]
#[tokio::test]
async fn a_switch_while_the_hooks_run_puts_no_commit_on_the_other_branch() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["branch", "side"]);
    common::hook(&boat, "pre-commit", "git symbolic-ref HEAD refs/heads/side");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    assert_eq!(kind(commit(&repository, "Two", &["a"]).await), FailureKind::ChangedMeanwhile);
    assert_eq!((boat.id("main"), boat.id("side")), (first.clone(), first));
    assert_eq!((repository.undos().await.unwrap(), read(&boat, "a").as_str()), (vec![], "2\n"));
}

/// Without a branch `HEAD` is all there is, and it can become a branch meanwhile.
#[cfg(unix)]
#[tokio::test]
async fn a_commit_on_no_branch_lands_on_none() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["branch", "side"]);
    boat.git(&["checkout", "-q", "--detach"]);
    common::hook(&boat, "pre-commit", "git symbolic-ref HEAD refs/heads/side");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    assert_eq!(kind(commit(&repository, "Two", &["a"]).await), FailureKind::ChangedMeanwhile);
    assert_eq!((boat.id("main"), boat.id("side")), (first.clone(), first.clone()));
    assert_eq!((repository.undos().await.unwrap(), read(&boat, "a").as_str()), (vec![], "2\n"));

    // A branch that begins at the new commit is none it came to by mistake.
    boat.git(&["checkout", "-q", "--detach"]);
    fs::remove_file(boat.git_dir().join("hooks/pre-commit")).unwrap();
    common::hook(&boat, "post-commit", "git branch later && git symbolic-ref HEAD refs/heads/later");
    let repository = harbour.open(&boat).await;
    let made = commit(&repository, "Two", &["a"]).await.unwrap();
    assert_eq!((boat.id("later"), boat.id("later~1")), (made.id, first));
}

/// A hook that commits something itself does it on top of ours, and both stay.
#[cfg(unix)]
#[tokio::test]
async fn a_commit_that_a_hook_makes_after_ours_stays() {
    for (content, amend) in [(true, false), (false, false), (true, true), (false, true)] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.write("a", "1\n");
        let first = boat.commit("One");
        let make =
            if content { "echo built > built; git add built; git commit -q -m Built" } else { "git commit -q --allow-empty -m Built" };
        common::hook(&boat, "post-commit", &format!("[ ! -e .git/again ] || exit 0; touch .git/again; {make}"));
        boat.write("a", "2\n");
        boat.write("b", "staged\n");
        boat.git(&["add", "b"]);
        let repository = harbour.open(&boat).await;
        let wanted = CommitRequest { amend, ..request(&repository, "Two", &["a"]).await };
        let made = repository.commit(&wanted, &Control::default()).await.unwrap();
        let log = boat.git(&["log", "--format=%s"]);
        assert_eq!(log, if amend { "Built\nTwo" } else { "Built\nTwo\nOne" }, "{content} {amend}");
        assert_eq!((boat.id("HEAD~1"), boat.git(&["show", "HEAD:a"]).as_str(), made.index_behind), (made.id, "2", None));
        let open: Vec<_> = status(&repository).await.changes.into_iter().map(|change| change.path).collect();
        assert_eq!((open, boat.git(&["show", ":b"]).as_str()), (vec![path("b")], "staged"));
        // What came on top is not given up for it.
        let top = boat.id("HEAD");
        assert_eq!(kind(repository.take_back(made.undo, &Control::default()).await), FailureKind::ChangedMeanwhile);
        assert_eq!(boat.id("HEAD"), top);
        assert!(boat.try_git(&["cat-file", "-e", first.as_str()]).status.success());
    }
}

/// Between our last look and the start of git there is a moment. A `git` that commits something else first makes it long.
#[cfg(unix)]
#[tokio::test]
async fn a_commit_that_came_in_between_is_not_taken_back_by_ours() {
    use asya_for_git_git::{Git, Install};

    for amend in [false, true] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.write("a", "1\n");
        boat.commit("One");
        boat.write("a", "2\n");
        let program = harbour.path("git");
        let script = "#!/bin/sh\ncase \" $* \" in *' commit --file=-'*)\n\
            (unset GIT_INDEX_FILE; echo theirs > theirs; git add theirs; git commit -q -m Theirs) < /dev/null ;;\nesac\nexec git \"$@\"\n";
        fs::write(&program, script).unwrap();
        common::can_run(&program);
        let git = Git::find(Install { program: Some(program), ..harbour.install() }).await.unwrap();
        let repository = common::open(&git, &boat.root).await;
        let wanted = CommitRequest { amend, ..request(&repository, "Two", &["a"]).await };
        assert_eq!(kind(repository.commit(&wanted, &Control::default()).await), FailureKind::ChangedMeanwhile);
        assert_eq!(boat.git(&["log", "--format=%s"]), "Theirs\nOne", "{amend}");
        assert_eq!((read(&boat, "a").as_str(), read(&boat, "theirs").as_str()), ("2\n", "theirs\n"));
    }
}

/// The word to stop comes when the commit is there already, and on the wrong branch.
#[cfg(unix)]
#[tokio::test]
async fn one_that_is_stopped_after_it_landed_elsewhere_is_taken_off_too() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["branch", "side"]);
    common::hook(&boat, "pre-commit", "git symbolic-ref HEAD refs/heads/side");
    common::hook(&boat, "post-commit", "touch .git/waits; sleep 60");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let wanted = request(&repository, "Two", &["a"]).await;
    let control = Control::default();
    let stop = async {
        while !boat.git_dir().join("waits").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        control.cancel.cancel();
    };
    let (ended, ()) = tokio::join!(repository.commit(&wanted, &control), stop);
    assert!(ended.is_err());
    assert_eq!((boat.id("main"), boat.id("side"), read(&boat, "a").as_str()), (first.clone(), first, "2\n"));
}

/// The user brings a branch up to a commit that was made on none. That is no mistake of git.
#[cfg(unix)]
#[tokio::test]
async fn a_branch_that_was_brought_up_to_the_commit_keeps_it() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["checkout", "-q", "--detach"]);
    common::hook(&boat, "post-commit", "new=$(git rev-parse HEAD); git checkout -q main && git merge -q --ff-only $new");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let made = commit(&repository, "Two", &["a"]).await.unwrap();
    assert_eq!((boat.id("main"), boat.id("main~1"), read(&boat, "a").as_str()), (made.id, first, "2\n"));
}

/// What the disk does not say: the commit of a repository that keeps no log, and what only the index has.
#[tokio::test]
async fn a_look_sees_commits_without_a_log_and_what_only_the_index_has() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("out/b", "1\n");
    boat.commit("One");
    let inner = harbour.init("a/inner", &[]);
    inner.git(&["config", "core.logAllRefUpdates", "false"]);
    let first = inner.commit("One");
    boat.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{first},not here")]);
    fs::create_dir(boat.root.join("not here")).unwrap();
    boat.git(&["sparse-checkout", "set", "--no-cone", "/*", "!/out/"]);
    let repository = harbour.open(&boat).await;
    let look = async |name: &str| repository.look_at(&[path(name)]).await.unwrap();

    let before = look("inner").await;
    assert_eq!(before, look("inner").await);
    let second = inner.commit("Two");
    assert_ne!(before, look("inner").await);

    let blob = boat.git(&["rev-parse", "HEAD:a"]);
    boat.write("other", "other\n");
    let other = boat.git(&["hash-object", "-w", "other"]);
    assert_ne!(blob, other);
    for (name, entry) in [("not here", format!("160000,{second},not here")), ("out/b", format!("100644,{other},out/b"))] {
        let before = look(name).await;
        assert_eq!(before, look(name).await);
        boat.git(&["update-index", "--cacheinfo", &entry]);
        assert!(before != look(name).await, "{name}");
    }
}

#[tokio::test]
async fn files_that_were_looked_at_go_in_only_as_they_were() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("b", "1\n");
    let first = boat.commit("One");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let looked = Some(repository.look_at(&[path("a")]).await.unwrap());
    let wanted = CommitRequest { looked, ..request(&repository, "Two", &["a"]).await };
    // Somebody took it out of the index. What was seen stands on the disk as before, and that goes in.
    boat.git(&["rm", "-q", "--cached", "a"]);
    boat.write("b", "another file\n");
    let made = repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!((boat.id("HEAD~1"), boat.git(&["show", "--format=", "--name-only"]).as_str()), (first, "a"));
    assert_eq!(boat.git(&["show", "HEAD:a"]), "2");

    repository.take_back(made.undo, &Control::default()).await.unwrap();
    let again = CommitRequest { looked: Some(repository.look_at(&[path("a")]).await.unwrap()), ..wanted };
    boat.write("a", "2 and more\n");
    assert_eq!(kind(repository.commit(&again, &Control::default()).await), FailureKind::ChangedMeanwhile);
}

#[tokio::test]
async fn a_commit_without_a_name_is_refused() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "user.name", ""]);
    boat.write("a", "1\n");
    let repository = harbour.open(&boat).await;
    assert_eq!(kind(commit(&repository, "One", &["a"]).await), FailureKind::NoIdentity);
    assert!(status(&repository).await.head.commit().is_none());
}

#[cfg(unix)]
#[tokio::test]
async fn a_hook_that_says_no_leaves_everything_as_it_was() {
    for name in ["pre-commit", "commit-msg"] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.write("a", "1\n");
        boat.write("b", "1\n");
        let first = boat.commit("One");
        boat.write("a", "2\n");
        boat.write("b", "staged\n");
        boat.git(&["add", "b"]);
        common::hook(&boat, name, "echo not today >&2; exit 1");
        let index = boat.git(&["ls-files", "--stage"]);
        let repository = harbour.open(&boat).await;
        let wanted = request(&repository, "Two", &["a"]).await;
        let failure = repository.commit(&wanted, &Control::default()).await.unwrap_err();
        assert_eq!(failure.kind, FailureKind::Hook(name.into()));
        assert!(failure.details.contains("not today"));
        assert_eq!((boat.id("HEAD"), boat.git(&["ls-files", "--stage"])), (first, index));
        assert!(repository.undos().await.unwrap().is_empty());
        repository.commit(&CommitRequest { hooks: false, ..wanted }, &Control::default()).await.unwrap();
        assert_eq!(boat.git(&["show", ":b"]), "staged");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn what_a_hook_says_is_heard_while_it_runs() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    // It goes on only after somebody has heard its first line. What it writes as its answer stands among the rest: git puts it there.
    let script = "echo looking >&2; while [ ! -e heard ]; do sleep 0.05; done; echo at https://mara:hunter2hunter2@git.example; exit 1";
    common::hook(&boat, "pre-commit", script);
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let wanted = request(&repository, "Two", &["a"]).await;
    let (sender, mut lines) = tokio::sync::mpsc::channel(10);
    let control = Control { lines: Some(sender), ..Control::default() };
    let hear = async {
        let first = tokio::time::timeout(std::time::Duration::from_secs(20), lines.recv()).await.unwrap();
        boat.write("heard", "");
        first
    };
    let (ended, first) = tokio::join!(repository.commit(&wanted, &control), hear);
    assert_eq!(kind(ended), FailureKind::Hook("pre-commit".into()));
    assert_eq!(first.as_deref(), Some("looking"));
    let rest: Vec<_> = std::iter::from_fn(|| lines.try_recv().ok()).collect();
    assert!(rest.iter().any(|line| line.contains("git.example")) && !rest.concat().contains("hunter2"), "{rest:?}");
}

#[cfg(unix)]
#[tokio::test]
async fn a_hook_may_change_files_and_one_that_waits_is_stopped() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    common::hook(&boat, "pre-commit", "if [ -e wait ]; then touch waits; sleep 60; fi; echo formatted > a; git add a");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    commit(&repository, "Two", &["a"]).await.unwrap();
    assert_eq!((boat.git(&["show", "HEAD:a"]), read(&boat, "a").as_str()), ("formatted".into(), "formatted\n"));
    assert!(status(&repository).await.changes.is_empty());

    let second = boat.id("HEAD");
    assert_ne!(first, second);
    boat.write("a", "3\n");
    boat.write("wait", "");
    let control = Control::default();
    let wanted = request(&repository, "Three", &["a"]).await;
    let stop = async {
        while !boat.root.join("waits").exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
        control.cancel.cancel();
    };
    let (ended, ()) = tokio::join!(repository.commit(&wanted, &control), stop);
    assert_eq!(kind(ended), FailureKind::Cancelled);
    assert_eq!((boat.id("HEAD"), read(&boat, "a").as_str()), (second, "3\n"));
    assert!(!common::exists(&boat.git_dir().join("index.lock")));
}

#[tokio::test]
async fn an_index_that_is_locked_does_not_undo_the_commit() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.write("a", "2\n");
    let repository = harbour.open(&boat).await;
    let lock = boat.git_dir().join("index.lock");
    fs::write(&lock, "").unwrap();
    let done = commit(&repository, "Two", &["a"]).await.unwrap();
    assert_eq!((boat.id("HEAD"), done.index_behind.unwrap().kind), (done.id, FailureKind::Locked(lock.clone())));
    let seen = repository.look_at_lock(&lock).unwrap();
    fs::write(&lock, "somebody works").unwrap();
    assert_eq!(kind(repository.remove_lock(&seen, &Control::default()).await), FailureKind::ChangedMeanwhile);
    let seen = repository.look_at_lock(&lock).unwrap();
    repository.remove_lock(&seen, &Control::default()).await.unwrap();
    assert!(!lock.exists());
    assert_eq!(repository.look_at_lock(&boat.root.join("a")), None);
    repository.unstage(&[path("a")], &Control::default()).await.unwrap();
    assert!(status(&repository).await.changes.is_empty());
}

#[tokio::test]
async fn discarded_files_are_in_the_trash() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["changed", "gone", "old", "staged"] {
        boat.write(name, format!("{name}\n1\n2\n3\n"));
    }
    boat.write("folder/kept", "kept\n");
    boat.commit("One");
    boat.write("changed", "work\n");
    boat.write("new/deep/file", "new\n");
    boat.write("folder/kept", "not chosen\n");
    fs::remove_file(boat.root.join("gone")).unwrap();
    boat.git(&["mv", "old", "renamed"]);
    boat.write("staged", "in the index\n");
    boat.git(&["add", "staged"]);
    boat.write("staged", "on the disk\n");
    let index = boat.git(&["ls-files", "--stage"]);
    let repository = harbour.open(&boat).await;
    let files = changes(&repository, &["changed", "new/deep/file", "gone", "renamed", "staged"]).await;

    let none = repository.discard(&files, Gone::Trash(&no_trash), &Control::default()).await.unwrap();
    assert_eq!(none.no_trash, ["changed", "new/deep/file", "renamed", "staged"].map(path));
    assert_eq!((read(&boat, "changed").as_str(), read(&boat, "staged").as_str()), ("work\n", "on the disk\n"));
    fs::remove_file(boat.root.join("gone")).unwrap();

    let to_trash = trash(harbour.path("trash"));
    let files = changes(&repository, &["changed", "new/deep/file", "gone", "renamed", "staged"]).await;
    let done = repository.discard(&files, Gone::Trash(&to_trash), &Control::default()).await.unwrap();
    assert!(done.no_trash.is_empty());
    let left: Vec<_> = status(&repository).await.changes.into_iter().map(|change| change.path).collect();
    assert_eq!(left, [path("folder/kept")]);
    assert!(!boat.root.join("new").exists() && boat.root.join("old").exists());
    let thrown = contents(&harbour.path("trash"));
    for content in ["work\n", "new\n", "old\n1\n2\n3\n", "on the disk\n"] {
        assert!(thrown.contains(&content.as_bytes().to_vec()), "{content:?}");
    }
    repository.take_back(done.undo.unwrap(), &Control::default()).await.unwrap();
    assert_eq!(boat.git(&["ls-files", "--stage"]), index);
}

#[tokio::test]
async fn what_changed_since_it_was_shown_is_not_discarded() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n2\n3\n4\n");
    boat.commit("One");
    boat.git(&["mv", "a", "b"]);
    let repository = harbour.open(&boat).await;
    let renamed = changes(&repository, &["b"]).await;
    // The old name is somebody else's file now.
    boat.write("a", "other\n");
    let to_trash = trash(harbour.path("trash"));
    let failure = repository.discard(&renamed, Gone::Trash(&to_trash), &Control::default()).await.unwrap_err();
    assert!(matches!(failure.kind, FailureKind::ChangedMeanwhile | FailureKind::WouldOverwrite(_)));
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "b").as_str()), ("other\n", "1\n2\n3\n4\n"));
    assert_eq!(contents(&harbour.path("trash")), Vec::<Vec<u8>>::new());
}

#[tokio::test]
async fn chosen_lines_are_discarded_and_the_file_is_in_the_trash() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n2\n3\n");
    boat.commit("One");
    boat.write("a", "1\nx\n2\n3\ny\n");
    let repository = harbour.open(&boat).await;
    let change = changes(&repository, &["a"]).await.remove(0);
    let (diff, lines) = chosen(&repository, &change, &["x"]).await;
    let none = repository.discard_lines(&diff, &lines, Gone::Trash(&no_trash), &Control::default()).await.unwrap();
    assert_eq!((none.no_trash, read(&boat, "a").as_str()), (vec![path("a")], "1\nx\n2\n3\ny\n"));
    let to_trash = trash(harbour.path("trash"));
    repository.discard_lines(&diff, &lines, Gone::Trash(&to_trash), &Control::default()).await.unwrap();
    assert_eq!(read(&boat, "a"), "1\n2\n3\ny\n");
    assert_eq!(contents(&harbour.path("trash")), [b"1\nx\n2\n3\ny\n"]);
    // It is another file by now.
    assert_eq!(kind(repository.discard_lines(&diff, &lines, Gone::ForGood, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!(read(&boat, "a"), "1\n2\n3\ny\n");
}

#[tokio::test]
async fn twenty_are_kept_and_newer_work_is_never_taken_back() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let repository = harbour.open(&boat).await;
    let mut numbers = Vec::new();
    for number in 0..22 {
        boat.write("a", number.to_string());
        numbers.push(commit(&repository, "More", &["a"]).await.unwrap().undo);
    }
    let undos = repository.undos().await.unwrap();
    assert_eq!((undos.len(), undos[0].number, undos[0].state), (20, numbers[21], UndoState::Ready));
    assert_eq!(kind(repository.take_back(numbers[20], &Control::default()).await), FailureKind::ChangedMeanwhile);
    boat.git(&["commit", "-q", "--allow-empty", "-m", "In a terminal"]);
    assert_eq!(kind(repository.take_back(numbers[21], &Control::default()).await), FailureKind::ChangedMeanwhile);
    repository.forget(numbers[21]).await.unwrap();
    assert_eq!(repository.undos().await.unwrap().len(), 19);
}

#[tokio::test]
async fn a_linked_worktree_and_no_branch() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["worktree", "add", "-q", "--detach", "../b"]);
    let linked = harbour.boat("b");
    linked.write("a", "2\n");
    boat.write("a", "main\n");
    let repository = harbour.open(&linked).await;
    let done = commit(&repository, "Two", &["a"]).await.unwrap();
    assert_eq!((linked.id("HEAD"), boat.id("HEAD"), read(&boat, "a").as_str()), (done.id, first.clone(), "main\n"));
    // It belongs to that folder and not to this one.
    let main = harbour.open(&boat).await;
    assert_eq!(kind(main.take_back(done.undo, &Control::default()).await), FailureKind::ChangedMeanwhile);
    repository.take_back(done.undo, &Control::default()).await.unwrap();
    assert_eq!((linked.id("HEAD"), read(&linked, "a").as_str()), (first, "2\n"));
}

#[tokio::test]
async fn files_taken_out_of_the_index_one_by_one_are_one_undo() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("first", "1\n");
    let repository = harbour.open(&boat).await;
    let before = commit(&repository, "One", &["first"]).await.unwrap().undo;
    let names: Vec<_> = (0..25).map(|number| format!("file {number}")).collect();
    for name in &names {
        boat.write(name, format!("{name}\n"));
    }
    boat.git(&["add", "--all"]);
    let staged = boat.git(&["ls-files", "--stage"]);
    for name in &names {
        repository.unstage(&[path(name)], &Control::default()).await.unwrap();
    }
    assert_eq!(boat.git(&["ls-files"]), "first");
    let undos = repository.undos().await.unwrap();
    assert_eq!(undos.iter().map(|undo| undo.takes).collect::<Vec<_>>(), [Takes::Unstage, Takes::Commit]);
    assert_eq!(undos[1].number, before);
    repository.take_back(undos[0].number, &Control::default()).await.unwrap();
    assert_eq!(boat.git(&["ls-files", "--stage"]), staged);
}

#[tokio::test]
async fn what_is_staged_beside_a_conflict_is_kept_when_it_is_discarded() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.write("b", "1\n");
    boat.commit("One");
    boat.write("a", "stash\n");
    boat.git(&["stash", "push", "-q"]);
    boat.write("a", "2\n");
    boat.commit("Two");
    boat.try_git(&["stash", "apply"]);
    boat.write("b", "only in the index\n");
    boat.git(&["add", "b"]);
    boat.write("b", "on the disk\n");
    let repository = harbour.open(&boat).await;
    assert_eq!((status(&repository).await.operation, status(&repository).await.conflicts().count()), (None, 1));
    let to_trash = trash(harbour.path("trash"));
    let files = changes(&repository, &["b"]).await;
    let done = repository.discard(&files, Gone::Trash(&to_trash), &Control::default()).await.unwrap();
    assert_eq!((done.failure, read(&boat, "b").as_str()), (None, "1\n"));
    let undo = repository.undos().await.unwrap().remove(0);
    assert_eq!((Some(undo.number), undo.state), (done.undo, UndoState::OnlyKept));
    assert_eq!(boat.git(&["show", &format!("refs/asya-for-git/undo/{}^1:b", undo.number)]), "only in the index");
    assert_eq!(status(&repository).await.conflicts().count(), 1);
}

#[tokio::test]
async fn a_discard_that_is_stopped_tells_what_went() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["a", "b"] {
        boat.write(name, "1\n");
    }
    boat.commit("One");
    for name in ["a", "b"] {
        boat.write(name, format!("work on {name}\n"));
    }
    let repository = harbour.open(&boat).await;
    let control = Control::default();
    let (cancel, folder) = (control.cancel.clone(), harbour.path("trash"));
    fs::create_dir_all(&folder).unwrap();
    let stops = move |files: Vec<PathBuf>| -> Pin<Box<dyn Future<Output = Trashed> + Send>> {
        for file in files {
            fs::rename(&file, folder.join(file.file_name().unwrap())).unwrap();
        }
        cancel.cancel();
        Box::pin(async { Trashed::default() })
    };
    let files = changes(&repository, &["a", "b"]).await;
    let done = repository.discard(&files, Gone::Trash(&stops), &control).await.unwrap();
    assert!(done.cancelled && done.failure.is_none());
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "b").as_str()), ("1\n", "work on b\n"));
    assert_eq!(contents(&harbour.path("trash")), [b"work on a\n"]);
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_can_not_go_does_not_hide_those_that_went() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["a", "shut/b"] {
        boat.write(name, "1\n2\n");
    }
    boat.commit("One");
    boat.write("a", "work\n");
    boat.write("shut/b", "1\n2\nmore\n");
    let repository = harbour.open(&boat).await;
    let files = changes(&repository, &["a", "shut/b"]).await;
    let (diff, lines) = chosen(&repository, &files[1], &["more"]).await;
    let Some(_shut) = common::shut(&boat.root.join("shut")) else { return };
    let done = repository.discard(&files, Gone::ForGood, &Control::default()).await.unwrap();
    assert!(matches!(done.failure.unwrap().kind, FailureKind::AccessDenied(_)));
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "shut/b").as_str()), ("1\n2\n", "1\n2\nmore\n"));
    // Nor does the file lose anything if only some of its lines should go.
    assert!(matches!(
        kind(repository.discard_lines(&diff, &lines, Gone::ForGood, &Control::default()).await),
        FailureKind::AccessDenied(_)
    ));
    assert_eq!(read(&boat, "shut/b"), "1\n2\nmore\n");
}

/// Commits in them may be nowhere else, whatever the user said about the files.
#[tokio::test]
async fn a_repository_among_the_files_never_goes_for_good() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    for name in ["b", "deep/er/c"] {
        let inner = harbour.init(&format!("a/{name}"), &[]);
        inner.write("work", "nowhere else\n");
        inner.commit("Inside");
    }
    boat.write("deep/new", "new\n");
    let repository = harbour.open(&boat).await;
    let names = ["b", "deep/er/c", "deep/new"];
    let own = [path("b"), path("deep/er/c")];
    assert_eq!(repository.repositories_among(&names.map(path)).await.unwrap(), own);
    let files = changes(&repository, &names).await;
    let asked = repository.discard(&files, Gone::Trash(&common::no_trash), &Control::default()).await.unwrap();
    assert_eq!((asked.repositories.as_slice(), asked.no_trash.as_slice()), (&own[..], &[path("deep/new")][..]));
    let seen = repository.look_before_discard(&files).await.unwrap();
    let done = repository.discard_for_good(&seen, &Control::default()).await.unwrap();
    assert_eq!((done.repositories.as_slice(), done.went.as_slice(), done.failure), (&own[..], &[path("deep/new")][..], None));
    for name in ["b", "deep/er/c"] {
        assert_eq!(harbour.boat(&format!("a/{name}")).git(&["log", "--format=%s"]), "Inside");
        assert_eq!(read(&boat, &format!("{name}/work")), "nowhere else\n");
    }

    // Nor does a stash take them.
    boat.write("a", "2\n");
    repository.stash(false, &Control::default()).await.unwrap();
    assert_eq!(read(&boat, "a"), "1\n");
    assert_eq!(harbour.boat("a/b").git(&["log", "--format=%s"]), "Inside");

    // Out of a trash it can be taken again.
    let trash = common::trash(harbour.path("trash"));
    let files = changes(&repository, &["b", "deep/er/c"]).await;
    let done = repository.discard(&files, Gone::Trash(&trash), &Control::default()).await.unwrap();
    assert_eq!((done.went.as_slice(), done.repositories.len()), (&own[..], 0));
    assert!(common::exists(&harbour.path("trash/0-b/.git")) && !common::exists(&boat.root.join("b")));
}

#[tokio::test]
async fn lines_are_discarded_with_the_line_ends_of_the_disk() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("folder/.gitattributes", "*.txt text eol=crlf\n");
    boat.write("folder/a.txt", "1\r\n2\r\n");
    boat.commit("One");
    boat.write("folder/a.txt", "1\r\nx\r\n2\r\ny\r\n");
    let repository = harbour.open(&boat).await;
    let change = changes(&repository, &["folder/a.txt"]).await.remove(0);
    let (diff, lines) = chosen(&repository, &change, &["x"]).await;
    let done = repository.discard_lines(&diff, &lines, Gone::ForGood, &Control::default()).await.unwrap();
    assert_eq!((done.failure, read(&boat, "folder/a.txt").as_str()), (None, "1\r\n2\r\ny\r\n"));
    assert_eq!(status(&repository).await.changes.len(), 1);
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_that_loses_lines_stays_private() {
    use std::os::unix::fs::PermissionsExt as _;
    for to_trash in [true, false] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.write("a", "1\n");
        boat.commit("One");
        boat.write("a", "1\nmore\n");
        fs::set_permissions(boat.root.join("a"), fs::Permissions::from_mode(0o600)).unwrap();
        let repository = harbour.open(&boat).await;
        let change = changes(&repository, &["a"]).await.remove(0);
        let (diff, lines) = chosen(&repository, &change, &["more"]).await;
        let trash = trash(harbour.path("trash"));
        let gone = if to_trash { Gone::Trash(&trash) } else { Gone::ForGood };
        repository.discard_lines(&diff, &lines, gone, &Control::default()).await.unwrap();
        assert_eq!(read(&boat, "a"), "1\n");
        assert_eq!(fs::metadata(boat.root.join("a")).unwrap().permissions().mode() & 0o777, 0o600);
    }
}

#[tokio::test]
async fn the_old_name_of_a_renamed_file_goes_however_much_it_changed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("old", "1\n2\n3\n4\n5\n");
    boat.commit("One");
    boat.git(&["mv", "old", "new"]);
    let repository = harbour.open(&boat).await;
    let wanted = request(&repository, "Another name", &["new"]).await;
    boat.write("new", "nothing of it is left\n");
    boat.git(&["add", "new"]);
    repository.commit(&wanted, &Control::default()).await.unwrap();
    assert_eq!(boat.git(&["ls-tree", "--name-only", "HEAD"]), "new");
    assert_eq!(boat.git(&["show", "HEAD:new"]), "nothing of it is left");
    assert!(status(&repository).await.changes.is_empty());
}

#[tokio::test]
async fn what_was_written_after_the_question_stays() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["a", "b"] {
        boat.write(name, "1\n");
    }
    boat.commit("One");
    boat.write("a", "work on a\n");
    boat.write("b", "work on b\n");
    boat.write("new", "work on new\n");
    let repository = harbour.open(&boat).await;
    let files = changes(&repository, &["a", "b", "new"]).await;
    let none = repository.discard(&files, Gone::Trash(&no_trash), &Control::default()).await.unwrap();
    assert_eq!((none.went, none.no_trash.len()), (Vec::new(), 3));
    let seen = repository.look_before_discard(&files).await.unwrap();
    assert_eq!(seen.files().cloned().collect::<Vec<_>>(), files.iter().map(|change| change.path.clone()).collect::<Vec<_>>());
    boat.write("new", "typed since\n");
    assert_eq!(kind(repository.discard_for_good(&seen, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!((read(&boat, "a").as_str(), read(&boat, "new").as_str()), ("work on a\n", "typed since\n"));
    let seen = repository.look_before_discard(&files).await.unwrap();
    let done = repository.discard_for_good(&seen, &Control::default()).await.unwrap();
    assert_eq!((done.went.len(), done.failure), (3, None));
    assert_eq!((read(&boat, "a").as_str(), boat.root.join("new").exists()), ("1\n", false));
}

/// The trash takes one file and not the other, and only the other is asked for again.
#[tokio::test]
async fn those_that_went_are_named() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["a", "b"] {
        boat.write(name, "1\n");
    }
    boat.commit("One");
    boat.write("a", "work on a\n");
    boat.write("b", "work on b\n");
    let repository = harbour.open(&boat).await;
    let files = changes(&repository, &["a", "b"]).await;
    let only_a = |places: Vec<PathBuf>| -> Pin<Box<dyn Future<Output = Trashed> + Send>> {
        for place in places.iter().filter(|place| place.ends_with("a")) {
            fs::remove_file(place).unwrap();
        }
        Box::pin(async { Trashed::default() })
    };
    let done = repository.discard(&files, Gone::Trash(&only_a), &Control::default()).await.unwrap();
    assert_eq!((done.went, done.no_trash), (vec![path("a")], vec![path("b")]));
    let rest = changes(&repository, &["b"]).await;
    let seen = repository.look_before_discard(&rest).await.unwrap();
    assert_eq!(repository.discard_for_good(&seen, &Control::default()).await.unwrap().went, [path("b")]);
    assert_eq!((status(&repository).await.changes, read(&boat, "b").as_str()), (Vec::new(), "1\n"));
}

/// `git~1` is `.git` to NTFS. Hooks see our index, and nothing looks at its names again when a hook writes files out of it, so such a commit never gets into one.
#[tokio::test]
async fn a_commit_with_another_name_for_gits_own_folder_is_not_gone_on_from() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    let loose = ["-c", "core.protectNTFS=false"];
    let entry = format!("100644,{},git~1/config", boat.git(&["rev-parse", "HEAD:a"]));
    boat.git(&[&loose[..], &["update-index", "--add", "--cacheinfo", &entry]].concat());
    boat.git(&[&loose[..], &["commit", "-q", "-m", "Two"]].concat());
    boat.write("a", "2\n");
    let (second, config) = (boat.id("HEAD"), fs::read(boat.git_dir().join("config")).unwrap());
    let repository = harbour.open(&boat).await;
    for stands_in_the_index in [true, false] {
        if !stands_in_the_index {
            boat.git(&[&loose[..], &["update-index", "--force-remove", "git~1/config"]].concat());
        }
        let refused = commit(&repository, "Three", &["a"]).await.unwrap_err();
        assert!(refused.details.contains("with the name git~1/config"), "{refused:?}");
        assert_eq!((boat.id("HEAD"), read(&boat, "a")), (second.clone(), "2\n".to_owned()));
        assert_eq!(fs::read(boat.git_dir().join("config")).unwrap(), config);
    }
}
