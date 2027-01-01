//! Clones, new repositories, worktrees and the small things.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

use asya_for_git_git::{Checkout, CloneRequest, ConfigKey, Control, Gone, Ignored, Leaving, NewRepository, Removed};
use asya_for_git_model::{FailureKind, RemoteAddress, Revision, WorktreeState};
use common::{Harbour, branch, commit, contents, exists, kind, no_trash, path, read, status, text, trash};

#[tokio::test]
async fn a_clone_is_whole_or_not_there() {
    let harbour = Harbour::new();
    let boat = harbour.init("server", &[]);
    boat.write("a", "1\n");
    let tip = boat.commit("One");
    boat.git(&["branch", "side"]);
    let git = harbour.git().await;
    let address = |name: &str| RemoteAddress::parse(harbour.path(name).to_str().unwrap()).unwrap();
    let folder = harbour.path("new/clone");
    let mut request = CloneRequest { address: address("server"), folder: folder.clone(), branch: Some(branch("side")), submodules: true };
    assert_eq!(git.clone_repository(&request, &Control::default()).await.unwrap(), folder);
    let clone = harbour.boat("new/clone");
    assert_eq!((clone.id("HEAD"), clone.git(&["branch", "--show-current"]).as_str()), (tip, "side"));
    assert!(matches!(kind(git.clone_repository(&request, &Control::default()).await), FailureKind::Exists(_)));

    fs::create_dir_all(harbour.path("empty")).unwrap();
    (request.address, request.folder, request.branch) = (address("nowhere"), harbour.path("empty"), None);
    assert!(git.clone_repository(&request, &Control::default()).await.is_err());
    request.address = address("server");
    let stopped = Control::default();
    stopped.cancel.cancel();
    assert_eq!(kind(git.clone_repository(&request, &stopped).await), FailureKind::Cancelled);
    // Nothing is left beside it.
    let hidden = |entry: &fs::DirEntry| entry.file_name().to_string_lossy().starts_with(".asya");
    let left = [harbour.path("new"), harbour.path("")]
        .iter()
        .flat_map(|folder| fs::read_dir(folder).unwrap().flatten())
        .any(|entry| hidden(&entry));
    assert!(!left && fs::read_dir(harbour.path("empty")).unwrap().next().is_none());
    git.clone_repository(&request, &Control::default()).await.unwrap();
    assert_eq!(read(&harbour.boat("empty"), "a"), "1\n");
}

#[tokio::test]
async fn a_new_repository_leaves_the_files_that_are_there() {
    let harbour = Harbour::new();
    let git = harbour.git().await;
    let boat = harbour.boat("new");
    boat.write("README.md", "mine\n");
    boat.write("notes", "mine too\n");
    let mut new = NewRepository {
        folder: boat.root.clone(),
        branch: None,
        files: vec![(path("README.md"), b"# new\n".to_vec()), (path(".gitignore"), b"*.log\n".to_vec())],
        commit: Some(text("Begin")),
    };
    let created = git.create_repository(&new, &Control::default()).await.unwrap();
    assert_eq!(created.no_commit, None);
    assert_eq!(boat.git(&["show", "--name-only", "--format=%s", "HEAD"]), "Begin\n\n.gitignore");
    assert_eq!((read(&boat, "README.md").as_str(), boat.git(&["branch", "--show-current"]).as_str()), ("mine\n", "main"));
    assert!(matches!(kind(git.create_repository(&new, &Control::default()).await), FailureKind::Exists(_)));
    (new.folder, new.branch, new.files) = (harbour.path("other"), Some(branch("trunk")), Vec::new());
    assert_eq!(git.create_repository(&new, &Control::default()).await.unwrap().no_commit, None);
    assert_eq!(harbour.boat("other").git(&["log", "--format=%s %D"]), "Begin HEAD -> trunk");
}

#[tokio::test]
async fn worktrees_come_move_and_go_to_the_trash() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    let repository = harbour.open(&boat).await;
    let (folder, moved) = (harbour.path("side"), harbour.path("moved"));
    let new = Checkout::New { name: branch("side"), from: Revision::Head };
    repository.add_worktree(&folder, &new, &Control::default()).await.unwrap();
    assert!(matches!(kind(repository.add_worktree(&folder, &new, &Control::default()).await), FailureKind::Exists(_)));
    let taken = repository.add_worktree(&harbour.path("again"), &Checkout::Branch(branch("side")), &Control::default()).await;
    assert!(matches!(kind(taken), FailureKind::BranchElsewhere(_)));
    repository.move_worktree(&folder, &moved, &Control::default()).await.unwrap();
    let side = harbour.boat("moved");
    side.write("a", "work\n");
    side.write("new", "new\n");
    side.write("built/one", "1\n");
    side.write("built/two", "2\n");
    boat.write(".git/info/exclude", "built/\n");
    assert_eq!(repository.leaving(&moved).await.unwrap(), Leaving { uncommitted: 2, ignored: 1, submodules: false });

    let to_trash = trash(harbour.path("trash"));
    let gone = Gone::Trash(&to_trash);
    let told = |uncommitted| Leaving { uncommitted, ignored: 1, submodules: false };
    repository.lock_worktree(&moved, Some("-on a disk"), &Control::default()).await.unwrap();
    let locked = repository.remove_worktree(&moved, told(2), gone, &Control::default()).await.unwrap();
    assert_eq!(locked, Removed::Locked(Some("-on a disk".into())));
    repository.lock_worktree(&moved, None, &Control::default()).await.unwrap();
    assert_eq!(kind(repository.remove_worktree(&moved, told(1), gone, &Control::default()).await), FailureKind::ChangedMeanwhile);
    let not_told = Leaving { ignored: 0, ..told(2) };
    assert_eq!(kind(repository.remove_worktree(&moved, not_told, gone, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!(repository.remove_worktree(&moved, told(2), Gone::Trash(&no_trash), &Control::default()).await.unwrap(), Removed::NoTrash);
    assert_eq!(read(&side, "a"), "work\n");
    assert_eq!(kind(repository.remove_worktree(&boat.root, told(9), gone, &Control::default()).await), FailureKind::ChangedMeanwhile);
    side.git(&["checkout", "-q", "--detach"]);
    let detached = side.git(&["commit", "-q", "--allow-empty", "-m", "Nowhere else"]);
    assert_eq!(detached, "");
    let tip = side.id("HEAD");
    assert!(matches!(repository.remove_worktree(&moved, told(2), gone, &Control::default()).await.unwrap(), Removed::Done(_)));
    assert_eq!(repository.worktrees().await.unwrap().len(), 1);
    assert!(contents(&harbour.path("trash")).contains(&b"work\n".to_vec()));
    assert!(repository.undos().await.unwrap()[0].kept.contains(&tip));
    assert_eq!(boat.id("side"), first);
}

#[tokio::test]
async fn an_entry_without_a_folder_is_pruned() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.git(&["worktree", "add", "-q", "--detach", "../gone"]);
    let lost = harbour.boat("gone");
    lost.git(&["commit", "-q", "--allow-empty", "-m", "Lost"]);
    let tip = lost.id("HEAD");
    fs::remove_dir_all(&lost.root).unwrap();
    let repository = harbour.open(&boat).await;
    assert_eq!(repository.worktrees().await.unwrap()[1].state, WorktreeState::Missing);
    repository.prune_worktrees(&Control::default()).await.unwrap().unwrap();
    assert_eq!((repository.worktrees().await.unwrap().len(), &repository.undos().await.unwrap()[0].kept), (1, &vec![tip]));
}

#[tokio::test]
async fn ignored_files_and_settings() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".gitignore", "*.old");
    for name in ["a[1]", "a1", "#x", "logs/one", "b.tmp"] {
        boat.write(name, "x");
    }
    let repository = harbour.open(&boat).await;
    let what = [Ignored::File(path("a[1]")), Ignored::File(path("#x")), Ignored::Folder(path("logs")), Ignored::Ending("tmp".into())];
    repository.ignore(&what, &Control::default()).await.unwrap();
    assert_eq!(read(&boat, ".gitignore"), "*.old\n/a\\[1]\n/#x\n/logs/\n*.tmp\n");
    let left: Vec<_> = status(&repository).await.changes.into_iter().map(|change| change.path).collect();
    assert_eq!(left, [path(".gitignore"), path("a1")]);

    let key = ConfigKey::new("user.name").unwrap();
    repository.set_setting(&key, Some("-Mara of the lamp"), &Control::default()).await.unwrap();
    assert_eq!(repository.setting(&key).await.unwrap().unwrap().value, "-Mara of the lamp");
    commit(&repository, "One", &["a1"]).await.unwrap();
    assert_eq!(boat.git(&["log", "--format=%an"]), "-Mara of the lamp");
    for _ in 0..2 {
        repository.set_setting(&key, None, &Control::default()).await.unwrap();
    }
    assert_eq!(repository.setting(&key).await.unwrap().unwrap().value, "Mara");
    let git = harbour.git().await;
    git.set_global_setting(&key, Some("Mara II")).await.unwrap();
    assert_eq!(repository.setting(&key).await.unwrap().unwrap().value, "Mara II");
}

#[cfg(unix)]
#[tokio::test]
async fn a_gitignore_that_leads_elsewhere_is_not_written() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    fs::write(harbour.path("elsewhere"), "").unwrap();
    std::os::unix::fs::symlink(harbour.path("elsewhere"), boat.root.join(".gitignore")).unwrap();
    let repository = harbour.open(&boat).await;
    let refused = repository.ignore(&[Ignored::Ending("log".into())], &Control::default()).await;
    assert_eq!(kind(refused), FailureKind::AccessDenied(boat.root.join(".gitignore")));
    assert_eq!(fs::read(harbour.path("elsewhere")).unwrap(), b"");
}

/// It can lie where Git does not look, as in a folder that is ignored.
#[tokio::test]
async fn a_worktree_with_a_repository_in_it_never_goes_for_good() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".gitignore", "built/\n");
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    let folder = harbour.path("side");
    let new = Checkout::New { name: branch("side"), from: Revision::Head };
    repository.add_worktree(&folder, &new, &Control::default()).await.unwrap();
    let inner = harbour.init("side/built/inner", &[]);
    inner.write("work", "nowhere else\n");
    inner.commit("Inside");
    let told = repository.leaving(&folder).await.unwrap();
    for gone in [Gone::ForGood, Gone::Trash(&no_trash)] {
        let removed = repository.remove_worktree(&folder, told, gone, &Control::default()).await.unwrap();
        let Removed::Repositories(own) = removed else { panic!("{removed:?}") };
        assert!(own.len() == 1 && own[0].ends_with("side/built/inner"), "{own:?}");
        assert_eq!(inner.git(&["log", "--format=%s"]), "Inside");
    }
    fs::remove_dir_all(&inner.root).unwrap();
    let told = repository.leaving(&folder).await.unwrap();
    assert!(matches!(repository.remove_worktree(&folder, told, Gone::ForGood, &Control::default()).await.unwrap(), Removed::Done(_)));
    assert!(!exists(&folder));
}

#[tokio::test]
async fn submodules_are_brought_to_their_commit() {
    let harbour = Harbour::new();
    let part = harbour.init("part", &[]);
    part.write("p", "1\n");
    part.commit("One");
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "add", "-q", part.root.to_str().unwrap(), "part"]);
    boat.commit("With a part");
    boat.git(&["submodule", "deinit", "-q", "--all"]);
    let repository = harbour.open(&boat).await;
    let chosen = Control { folders: true, ..Control::default() };
    repository.update_submodules(&chosen).await.unwrap();
    assert!(exists(&boat.root.join("part/p")));
    // Its own changes belong to it: they are not discarded from outside.
    boat.write("part/p", "work\n");
    let changed = common::changes(&repository, &["part"]).await;
    let failure = repository.discard(&changed, Gone::ForGood, &Control::default()).await;
    assert_eq!(kind(failure), FailureKind::WouldOverwrite(vec![path("part")]));
    assert_eq!(read(&boat, "part/p"), "work\n");
}

#[tokio::test]
async fn commits_in_the_submodules_of_a_worktree_are_told_of() {
    let harbour = Harbour::new();
    let part = harbour.init("part", &[]);
    part.write("p", "1\n");
    part.commit("One");
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "add", "-q", part.root.to_str().unwrap(), "part"]);
    boat.commit("With a part");
    for name in ["side", "empty"] {
        boat.git(&["worktree", "add", "-q", "--detach", &format!("../{name}")]);
    }
    let side = harbour.boat("side");
    side.git(&["submodule", "--quiet", "update", "--init"]);
    let inside = harbour.boat("side/part");
    inside.commit("Never pushed");
    let repository = harbour.open(&boat).await;
    let found = repository.leaving(&side.root).await.unwrap();
    assert!(found.submodules);
    let to_trash = trash(harbour.path("trash"));
    let gone = Gone::Trash(&to_trash);
    let not_told = Leaving { submodules: false, ..found };
    assert_eq!(kind(repository.remove_worktree(&side.root, not_told, gone, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!(inside.git(&["log", "-1", "--format=%s"]), "Never pushed");

    // With its folder gone it is still the only place that has them.
    fs::remove_dir_all(&side.root).unwrap();
    fs::remove_dir_all(harbour.path("empty")).unwrap();
    repository.prune_worktrees(&Control::default()).await.unwrap();
    let left: Vec<_> = repository.worktrees().await.unwrap().into_iter().skip(1).map(|worktree| worktree.folder).collect();
    assert_eq!(left, std::slice::from_ref(&side.root));
    let found = repository.leaving(&side.root).await.unwrap();
    assert!(found.submodules);
    assert!(matches!(repository.remove_worktree(&side.root, found, gone, &Control::default()).await.unwrap(), Removed::Done(_)));
    assert_eq!(repository.worktrees().await.unwrap().len(), 1);
}

/// Before there is any repository: the first start of the app asks for these.
#[tokio::test]
async fn the_users_own_settings_need_no_repository() {
    let harbour = Harbour::new();
    let git = harbour.git().await;
    for (name, value) in [("user.name", "Mara of the lamp"), ("user.email", "mara@lamp.example"), ("init.defaultBranch", "trunk")] {
        let key = ConfigKey::new(name).unwrap();
        git.set_global_setting(&key, Some(value)).await.unwrap();
        assert_eq!(git.global_setting(&key).await.unwrap().as_deref(), Some(value));
        git.set_global_setting(&key, None).await.unwrap();
        assert_eq!(git.global_setting(&key).await.unwrap(), None);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn hooks_of_a_template_come_into_a_clone_and_see_no_sign_in() {
    use std::os::unix::fs::PermissionsExt as _;
    let harbour = Harbour::new();
    let server = harbour.init("server", &[]);
    server.write("a", "1\n");
    let tip = server.commit("One");
    harbour.init("nothing", &[]);
    fs::create_dir_all(harbour.path("template/hooks")).unwrap();
    for name in ["post-checkout", "reference-transaction"] {
        let hook = harbour.path("template/hooks").join(name);
        let heard = harbour.path("heard");
        fs::write(&hook, format!("#!/bin/sh\n{{ echo \"hook ${{0##*/}} $*\"; env; }} >>'{}'\n", heard.display())).unwrap();
        fs::set_permissions(&hook, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let git = harbour.git().await;
    let template = harbour.path("template");
    git.set_global_setting(&ConfigKey::new("init.templateDir").unwrap(), template.to_str()).await.unwrap();
    let asking = asya_for_git_git::Asking {
        helper: "/nowhere/helper".into(),
        address: "address-of-the-app".into(),
        key: "one-time".into(),
        settings: Vec::new(),
    };
    let control = Control { asking: Some(asking), ..Control::default() };
    let request = |from: &str, to: &str| CloneRequest {
        address: RemoteAddress::parse(harbour.path(from).to_str().unwrap()).unwrap(),
        folder: harbour.path(to),
        branch: None,
        submodules: true,
    };
    git.clone_repository(&request("server", "clone"), &control).await.unwrap();
    let clone = harbour.boat("clone");
    assert!(clone.root.join(".git/hooks/post-checkout").exists());
    assert_eq!((read(&clone, "a").as_str(), clone.id("HEAD"), clone.git(&["status", "--porcelain"])), ("1\n", tip.clone(), String::new()));
    let heard = fs::read_to_string(harbour.path("heard")).unwrap();
    let hooks: Vec<_> = heard.lines().filter(|line| line.starts_with("hook ")).collect();
    assert_eq!(hooks, [format!("hook post-checkout {} {tip} 1", "0".repeat(40))]);
    assert!(!heard.contains("one-time") && !heard.contains("address-of-the-app"), "{heard}");
    // The folder without hooks was only for the clone.
    assert!(!fs::read_to_string(clone.root.join(".git/config")).unwrap().contains("hooksPath"));

    // Nothing is checked out of an empty one.
    git.clone_repository(&request("nothing", "empty"), &control).await.unwrap();
    assert!(harbour.path("empty/.git").exists());
    // A hook that fails leaves nothing behind, as before.
    fs::write(harbour.path("template/hooks/post-checkout"), "#!/bin/sh\nexit 1\n").unwrap();
    assert_eq!(kind(git.clone_repository(&request("server", "third"), &control).await), FailureKind::Hook("post-checkout".into()));
    assert!(!harbour.path("third").exists());
}
