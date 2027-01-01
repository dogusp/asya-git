//! Real repositories, changed by the real `git` and by hand. Nothing of the user's own configuration reaches them.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use asya_for_git_model::RepoPath;
use asya_for_git_watch::{Changes, Event, Events, Ignores, Layout, Options, StartError, Watch, start};
use tempfile::TempDir;
use tokio::time::timeout;

/// No system takes this long to tell of a change.
const LIMIT: Duration = Duration::from_secs(20);
/// After this long without an event none comes: ten times what they wait for quiet.
const SILENCE: Duration = Duration::from_millis(500);

const OPTIONS: Options = Options {
    quiet: Duration::from_millis(50),
    most: Duration::from_millis(400),
    storm: Duration::from_millis(1_600),
    poll: Duration::from_millis(300),
    most_folders: None,
};

struct Harbour(TempDir);

struct Boat {
    root: PathBuf,
    home: PathBuf,
}

impl Harbour {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        fs::write(
            folder.path().join("config"),
            "[user]\n\tname = Mara\n\temail = mara@boats.example\n[init]\n\tdefaultBranch = main\n[commit]\n\tgpgSign = false\n\
             [core]\n\tautocrlf = false\n\texcludesFile = none\n[protocol \"file\"]\n\tallow = always\n[gc]\n\tauto = 0\n[maintenance]\n\tauto = false\n",
        )
        .unwrap();
        fs::write(folder.path().join("system"), "").unwrap();
        Self(folder)
    }

    fn boat(&self, name: &str) -> Boat {
        let home = dunce::canonicalize(self.0.path()).unwrap();
        Boat { root: home.join(name), home }
    }

    /// A repository with one commit; `target/` is ignored.
    fn repository(&self, name: &str) -> Boat {
        let boat = self.boat(name);
        fs::create_dir(&boat.root).unwrap();
        boat.git(&["init", "-q"]);
        boat.write(".gitignore", "target/\n");
        boat.write("bow.txt", "short\n");
        boat.commit("First");
        boat
    }
}

impl Boat {
    fn try_git(&self, arguments: &[&str]) -> std::process::Output {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        command
            .args(arguments)
            .current_dir(&self.root)
            .env("HOME", &self.home)
            .env("XDG_CONFIG_HOME", &self.home)
            .env("GIT_CONFIG_GLOBAL", self.home.join("config"))
            .env("GIT_CONFIG_SYSTEM", self.home.join("system"))
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .unwrap()
    }

    fn git(&self, arguments: &[&str]) -> String {
        let output = self.try_git(arguments);
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        String::from_utf8(output.stdout).unwrap().trim_end().to_owned()
    }

    fn write(&self, name: &str, content: &str) {
        let file = self.root.join(name);
        fs::create_dir_all(file.parent().unwrap()).unwrap();
        fs::write(file, content).unwrap();
    }

    fn commit(&self, message: &str) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "-q", "-m", message]);
    }

    fn layout(&self) -> Layout {
        let folder = |option| PathBuf::from(self.git(&["rev-parse", "--path-format=absolute", option]));
        Layout { worktree: Some(folder("--show-toplevel")), git_dir: folder("--git-dir"), common_dir: folder("--git-common-dir") }
    }

    async fn watch(&self) -> (Watch, Events) {
        let (watch, mut events) = start(self.layout(), ignores(), OPTIONS).await.unwrap();
        // macOS may still tell what was before.
        rest(&mut events).await;
        (watch, events)
    }
}

fn ignores() -> Ignores {
    Arc::new(|path: &RepoPath, is_folder: bool| is_folder && path.as_bytes() == b"target")
}

/// Takes events until nothing comes any more, and gives all that they told.
async fn rest(events: &mut Events) -> Changes {
    let mut all = Changes::NONE;
    while let Ok(event) = timeout(SILENCE, events.next()).await {
        match event {
            Some(Event::Changed(changes)) => all |= changes,
            other => panic!("{other:?}"),
        }
    }
    all
}

/// Waits until `wanted` was told, in one event or several.
async fn told(events: &mut Events, wanted: Changes) {
    let mut all = Changes::NONE;
    while !all.contains(wanted) {
        match timeout(LIMIT, events.next()).await {
            Ok(Some(Event::Changed(changes))) => all |= changes,
            other => panic!("{other:?} while waiting for {wanted:?}, after {all:?}"),
        }
    }
}

async fn silent(events: &mut Events) {
    let all = rest(events).await;
    assert!(all.is_empty(), "{all:?}");
}

#[tokio::test]
async fn a_changed_file_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    boat.write("bow.txt", "longer\n");
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
    fs::remove_file(boat.root.join("bow.txt")).unwrap();
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
}

#[tokio::test]
async fn what_git_does_is_told_by_its_kind() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    boat.write("bow.txt", "longer\n");
    rest(&mut events).await;
    boat.git(&["add", "bow.txt"]);
    assert_eq!(rest(&mut events).await, Changes::INDEX);
    boat.git(&["commit", "-q", "-m", "Longer bow"]);
    assert!(rest(&mut events).await.contains(Changes::REFS));
    boat.git(&["switch", "-q", "-c", "fix"]);
    told(&mut events, Changes::HEAD | Changes::REFS).await;
    rest(&mut events).await;
    boat.git(&["tag", "v1"]);
    assert_eq!(rest(&mut events).await, Changes::REFS);
    boat.git(&["config", "remote.origin.url", "https://git.example/heron.git"]);
    assert_eq!(rest(&mut events).await, Changes::CONFIGURATION);
}

#[tokio::test]
async fn looking_changes_nothing() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    boat.git(&["--no-optional-locks", "status", "--porcelain=v2"]);
    boat.git(&["log", "-1"]);
    silent(&mut events).await;
}

#[tokio::test]
async fn an_operation_that_stops_in_the_middle_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.git(&["switch", "-q", "-c", "fix"]);
    boat.write("bow.txt", "longer\n");
    boat.commit("Longer");
    boat.git(&["switch", "-q", "main"]);
    boat.write("bow.txt", "broader\n");
    boat.commit("Broader");
    let (_watch, mut events) = boat.watch().await;
    assert!(!boat.try_git(&["rebase", "fix"]).status.success());
    told(&mut events, Changes::HEAD | Changes::INDEX | Changes::WORKING_TREE).await;
    rest(&mut events).await;
    boat.git(&["rebase", "--abort"]);
    told(&mut events, Changes::HEAD).await;
}

#[tokio::test]
async fn an_older_stash_that_goes_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    for bow in ["longer\n", "broader\n"] {
        boat.write("bow.txt", bow);
        boat.git(&["stash", "push", "-q"]);
        told(&mut events, Changes::REFS).await;
        rest(&mut events).await;
    }
    boat.git(&["stash", "drop", "-q", "stash@{1}"]);
    assert!(rest(&mut events).await.contains(Changes::REFS));
}

#[tokio::test]
async fn branches_in_new_folders_are_followed() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.write("bow.txt", "longer\n");
    boat.commit("Longer");
    let (_watch, mut events) = boat.watch().await;
    boat.git(&["branch", "fix/bow/long"]);
    told(&mut events, Changes::REFS).await;
    rest(&mut events).await;
    boat.git(&["branch", "-f", "fix/bow/long", "HEAD~1"]);
    assert_eq!(rest(&mut events).await, Changes::REFS);
}

#[tokio::test]
async fn a_folder_of_branches_that_comes_back_is_followed() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.write("bow.txt", "longer\n");
    boat.commit("Longer");
    boat.git(&["branch", "fix/one"]);
    let (_watch, mut events) = boat.watch().await;
    for name in ["fix/two", "fix/three"] {
        let old = boat.git(&["for-each-ref", "--format=%(refname:short)", "refs/heads/fix"]);
        boat.git(&["branch", "-q", "-D", &old]);
        told(&mut events, Changes::REFS).await;
        rest(&mut events).await;
        boat.git(&["branch", name]);
        told(&mut events, Changes::REFS).await;
        rest(&mut events).await;
        boat.git(&["branch", "-f", name, "HEAD~1"]);
        assert_eq!(rest(&mut events).await, Changes::REFS, "{name}");
    }
}

#[tokio::test]
async fn a_worktree_in_a_bare_repository_is_watched() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.git(&["clone", "-q", "--bare", ".", "../boats"]);
    harbour.boat("boats").git(&["worktree", "add", "-q", "main"]);
    let main = harbour.boat("boats/main");
    let (_watch, mut events) = main.watch().await;
    main.write("bow.txt", "longer\n");
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
    main.commit("Longer");
    told(&mut events, Changes::INDEX | Changes::REFS).await;
    rest(&mut events).await;
    main.write("hull/one.txt", "1\n");
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
}

#[tokio::test]
async fn new_folders_are_followed() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    fs::create_dir_all(boat.root.join("hull/ribs/oak")).unwrap();
    rest(&mut events).await;
    boat.write("hull/ribs/oak/one.txt", "1\n");
    told(&mut events, Changes::WORKING_TREE).await;
    rest(&mut events).await;
    fs::rename(boat.root.join("hull"), boat.root.join("body")).unwrap();
    told(&mut events, Changes::WORKING_TREE).await;
    rest(&mut events).await;
    boat.write("body/ribs/oak/one.txt", "2\n");
    told(&mut events, Changes::WORKING_TREE).await;
}

#[tokio::test]
async fn what_is_ignored_is_not_told() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.write("target/debug/old.o", "0");
    let (watch, mut events) = boat.watch().await;
    for number in 0..50 {
        boat.write(&format!("target/debug/{number}.o"), "0");
    }
    fs::create_dir(boat.root.join("target/release")).unwrap();
    fs::write(boat.root.join(".git/index.lock"), "").unwrap();
    fs::remove_file(boat.root.join(".git/index.lock")).unwrap();
    silent(&mut events).await;
    boat.write(".gitignore", "target/\nbuild/\n");
    told(&mut events, Changes::WORKING_TREE | Changes::IGNORE_RULES).await;
    rest(&mut events).await;
    watch.rules_changed();
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE, "what was ignored until then was not told");
}

#[tokio::test]
async fn our_own_operation_is_one_event_at_its_end() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (watch, mut events) = boat.watch().await;
    let hold = watch.hold();
    boat.git(&["switch", "-q", "-c", "fix"]);
    boat.write("bow.txt", "longer\n");
    assert!(timeout(SILENCE, events.next()).await.is_err(), "nothing while it runs");
    boat.commit("Longer");
    drop(hold);
    let wanted = Changes::HEAD | Changes::REFS | Changes::INDEX | Changes::WORKING_TREE;
    match timeout(LIMIT, events.next()).await {
        Ok(Some(Event::Changed(changes))) => assert!(changes.contains(wanted), "{changes:?}"),
        other => panic!("{other:?}"),
    }
    silent(&mut events).await;
}

#[tokio::test]
async fn a_storm_is_told_now_and_then() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    let file = boat.root.join("log.txt");
    let writer = tokio::task::spawn_blocking(move || {
        let start = Instant::now();
        while start.elapsed() < Duration::from_secs(3) {
            fs::write(&file, format!("{:?}", start.elapsed())).unwrap();
            std::thread::sleep(Duration::from_millis(5));
        }
    });
    let mut during = 0;
    while !writer.is_finished() {
        if timeout(Duration::from_millis(100), events.next()).await.is_ok() {
            during += 1;
        }
    }
    writer.await.unwrap();
    // After 0.4, 1.2 and 2.8 seconds; a slow machine may put a pause between two writes.
    assert!((1..=20).contains(&during), "{during}");
}

#[tokio::test]
async fn waiting_can_be_given_up_at_any_time() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    boat.write("hull/one.txt", "1\n");
    let start = Instant::now();
    let mut told = Changes::NONE;
    let mut patience = Duration::from_micros(50);
    while told.is_empty() {
        assert!(start.elapsed() < LIMIT);
        if let Ok(Some(Event::Changed(changes))) = timeout(patience, events.next()).await {
            told = changes;
        }
        // Longer each time, so that it is given up at many places and arrives in the end.
        patience += patience / 4 + Duration::from_micros(1);
    }
    assert!(told.contains(Changes::WORKING_TREE));
}

#[tokio::test]
async fn a_folder_that_goes_is_the_last_event() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (_watch, mut events) = boat.watch().await;
    fs::remove_dir_all(&boat.root).unwrap();
    loop {
        match timeout(LIMIT, events.next()).await {
            // It may be told while the folder is being emptied.
            Ok(Some(Event::Changed(_))) => {}
            Ok(Some(Event::Gone)) => break,
            other => panic!("{other:?}"),
        }
    }
    assert_eq!(timeout(LIMIT, events.next()).await, Ok(None));
}

/// Windows moves no folder that somebody watches from under a watch, and tells nothing of the folder itself.
#[cfg(not(windows))]
#[tokio::test]
async fn a_folder_that_was_replaced_is_watched_on() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (watch, mut events) = boat.watch().await;
    let hold = watch.hold();
    fs::rename(&boat.root, harbour.boat("old").root).unwrap();
    harbour.boat("").git(&["clone", "-q", "old", "heron"]);
    drop(hold);
    told(&mut events, Changes::ALL).await;
    rest(&mut events).await;
    boat.write("bow.txt", "longer\n");
    told(&mut events, Changes::WORKING_TREE).await;
}

#[tokio::test]
async fn worktrees_hear_of_each_other() {
    let harbour = Harbour::new();
    let main = harbour.repository("heron");
    main.git(&["worktree", "add", "-q", "-b", "fix", "../heron-fix"]);
    let linked = harbour.boat("heron-fix");
    let (_watch, mut here) = linked.watch().await;
    let (_other_watch, mut there) = main.watch().await;

    linked.write("bow.txt", "longer\n");
    assert_eq!(rest(&mut here).await, Changes::WORKING_TREE);
    linked.commit("Longer");
    told(&mut here, Changes::INDEX | Changes::REFS).await;
    told(&mut there, Changes::REFS).await;
    rest(&mut here).await;
    rest(&mut there).await;

    main.git(&["switch", "-q", "-c", "other"]);
    told(&mut here, Changes::WORKTREES | Changes::REFS).await;
    told(&mut there, Changes::HEAD).await;
    rest(&mut there).await;

    main.git(&["worktree", "add", "-q", "-b", "third", "../heron-third"]);
    told(&mut there, Changes::WORKTREES).await;
    rest(&mut there).await;
    harbour.boat("heron-third").git(&["switch", "-q", "-c", "fourth"]);
    told(&mut there, Changes::WORKTREES).await;
}

#[tokio::test]
async fn a_commit_in_a_submodule_changes_the_tree_around_it() {
    let harbour = Harbour::new();
    harbour.repository("rope");
    let boat = harbour.repository("heron");
    boat.git(&["submodule", "add", "-q", "../rope", "libs/rope"]);
    boat.commit("Rope");
    let (_watch, mut events) = boat.watch().await;
    harbour.boat("heron/libs/rope").git(&["commit", "-q", "--allow-empty", "-m", "Stronger"]);
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
}

#[tokio::test]
async fn a_submodule_of_a_linked_worktree_changes_the_tree_around_it() {
    let harbour = Harbour::new();
    harbour.repository("rope");
    let boat = harbour.repository("heron");
    boat.git(&["submodule", "add", "-q", "../rope", "libs/rope"]);
    boat.commit("Rope");
    boat.git(&["worktree", "add", "-q", "-b", "fix", "../heron-fix"]);
    let linked = harbour.boat("heron-fix");
    linked.git(&["submodule", "update", "-q", "--init"]);
    let (_watch, mut events) = linked.watch().await;
    harbour.boat("heron-fix/libs/rope").git(&["commit", "-q", "--allow-empty", "-m", "Stronger"]);
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
}

#[tokio::test]
async fn a_repository_that_begins_inside_is_followed() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.write("rope/one.txt", "1\n");
    let (_watch, mut events) = boat.watch().await;
    let inner = harbour.boat("heron/rope");
    inner.git(&["init", "-q"]);
    inner.commit("Rope");
    told(&mut events, Changes::WORKING_TREE).await;
    rest(&mut events).await;
    inner.git(&["commit", "-q", "--allow-empty", "-m", "Stronger"]);
    assert_eq!(rest(&mut events).await, Changes::WORKING_TREE);
}

#[tokio::test]
async fn a_bare_repository_is_watched() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.git(&["clone", "-q", "--bare", ".", "../heron.git"]);
    let bare = harbour.boat("heron.git").root;
    let layout = Layout { worktree: None, git_dir: bare.clone(), common_dir: bare };
    let (_watch, mut events) = start(layout, ignores(), OPTIONS).await.unwrap();
    rest(&mut events).await;
    boat.git(&["push", "-q", "../heron.git", "main:fix"]);
    told(&mut events, Changes::REFS).await;
}

#[tokio::test]
async fn what_is_not_there_cant_be_watched() {
    let nowhere = Path::new("/there/is/nothing/here").to_owned();
    let layout = Layout { worktree: None, git_dir: nowhere.clone(), common_dir: nowhere };
    assert!(matches!(start(layout, ignores(), OPTIONS).await, Err(StartError::NotThere)));
}

#[tokio::test]
async fn after_the_end_nothing_is_left() {
    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    let (watch, events) = boat.watch().await;
    let hold = watch.hold();
    drop(events);
    watch.rules_changed();
    watch.set_seen(false);
    drop(hold);
    boat.write("bow.txt", "longer\n");
    fs::remove_dir_all(&boat.root).unwrap();
}

/// Where every folder needs a watch, there can be too many.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn what_is_not_watched_is_looked_at_now_and_then() {
    use asya_for_git_watch::{Reach, Why};

    let harbour = Harbour::new();
    let boat = harbour.repository("heron");
    boat.write("hull/ribs/one.txt", "1\n");
    let options = Options { most_folders: Some(1), ..OPTIONS };
    let (watch, mut events) = start(boat.layout(), ignores(), options).await.unwrap();
    assert_eq!(events.next().await, Some(Event::Reach(Reach::Partly(Why::TooManyFolders))));
    assert_eq!(timeout(LIMIT, events.next()).await, Ok(Some(Event::Poll)));
    boat.write("bow.txt", "longer\n");
    loop {
        match timeout(LIMIT, events.next()).await {
            Ok(Some(Event::Poll)) => {}
            other => break assert_eq!(other, Ok(Some(Event::Changed(Changes::WORKING_TREE)))),
        }
    }
    watch.set_seen(false);
    assert!(timeout(SILENCE, events.next()).await.is_err());
    watch.set_seen(true);
    assert_eq!(timeout(LIMIT, events.next()).await, Ok(Some(Event::Poll)));
}
