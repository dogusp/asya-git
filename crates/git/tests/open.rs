//! Finding a repository, and what it would start.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::fs;

#[cfg(unix)]
use asya_for_git_git::Control;
use asya_for_git_git::{Found, ObjectFormat, Program, Programs, Starts};
use asya_for_git_model::FailureKind;
use common::{Boat, Harbour, path};

/// Makes a file that leaves a trace when it is started.
fn program(boat: &Boat, name: &str, trace: &str) {
    let file = boat.root.join(name);
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, format!("#!/bin/sh\ntouch '{}'\n", boat.root.join(trace).display())).unwrap();
    #[cfg(unix)]
    {
        common::can_run(&file);
    }
}

#[tokio::test]
async fn a_new_repository_is_found_from_any_folder_in_it() {
    let harbour = Harbour::new();
    let boat = harbour.init("a b\u{fc}", &[]);
    boat.write("deep/er/file", "x");
    let git = harbour.git().await;
    for folder in [boat.root.clone(), boat.root.join("deep/er"), boat.git_dir()] {
        let found = Found::look(&git, &folder).await.unwrap();
        let layout = found.layout();
        assert_eq!(layout.root.as_deref(), Some(boat.root.as_path()));
        assert_eq!((&layout.git_dir, &layout.common_dir), (&boat.git_dir(), &boat.git_dir()));
        assert!(!layout.bare && !layout.linked && !layout.shallow && !layout.sparse);
        assert_eq!(layout.objects, ObjectFormat::Sha1);
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_folder_may_end_with_a_line_break() {
    let harbour = Harbour::new();
    let boat = harbour.init("a\nb\n", &[]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    assert_eq!(found.layout().root.as_deref(), Some(boat.root.as_path()));
}

#[tokio::test]
async fn sha256_and_sparse_are_told() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &["--object-format=sha256"]);
    boat.write("in/a", "a");
    boat.write("out/b", "b");
    boat.commit("One");
    boat.git(&["sparse-checkout", "set", "in"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    assert_eq!((found.layout().objects, found.layout().sparse), (ObjectFormat::Sha256, true));
}

#[tokio::test]
async fn a_shallow_clone_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.commit("Two");
    let address = format!("file://{}", boat.root.display().to_string().replace('\\', "/"));
    harbour.boat(".").git(&["clone", "-q", "--depth=1", &address, "b"]);
    let found = Found::look(&harbour.git().await, &harbour.path("b")).await.unwrap();
    assert!(found.layout().shallow);
}

#[tokio::test]
async fn a_bare_one_and_its_worktree() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    harbour.boat(".").git(&["clone", "-q", "--bare", "a", "b.git"]);
    let bare = harbour.boat("b.git");
    bare.git(&["worktree", "add", "-q", "../w", "main"]);
    let git = harbour.git().await;

    let found = Found::look(&git, &bare.root).await.unwrap();
    assert!(found.layout().bare && found.layout().root.is_none());
    assert_eq!(found.layout().git_dir, bare.root);
    let refs = harbour.open(&bare).await.refs().await.unwrap();
    assert_eq!(refs.branches.len(), 1);

    let linked = Found::look(&git, &harbour.path("w")).await.unwrap();
    assert!(linked.layout().linked && !linked.layout().bare);
    assert_eq!(linked.layout().common_dir, bare.root);
}

#[tokio::test]
async fn a_folder_that_is_none_is_told() {
    let harbour = Harbour::new();
    fs::create_dir(harbour.path("plain")).unwrap();
    let git = harbour.git().await;
    for name in ["plain", "gone"] {
        let failure = Found::look(&git, &harbour.path(name)).await.unwrap_err();
        assert_eq!(failure.kind, FailureKind::RepositoryGone(harbour.path(name)));
    }
}

#[tokio::test]
async fn one_that_starts_nothing_opens_without_a_question() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let programs = found.programs().await.unwrap();
    assert!(programs.is_empty(), "{programs:?}");
    assert!(found.open(&programs, None).is_ok());
}

/// The list is asked for, and nothing on it runs before somebody agreed. Then it runs, which shows that the trap was a real one.
#[cfg(unix)]
#[tokio::test]
async fn nothing_runs_before_the_user_agreed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("file", "x");
    boat.commit("One");
    program(&boat, ".git/watch", "ran");
    boat.git(&["config", "core.fsmonitor", ".git/watch"]);

    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let programs = found.programs().await.unwrap();
    let wanted = Starts::Setting { key: "core.fsmonitor".into(), value: ".git/watch".into(), scripts: vec![boat.root.join(".git/watch")] };
    assert_eq!(programs.list().iter().map(|program| program.starts.clone()).collect::<Vec<_>>(), [wanted]);
    assert_eq!(found.clone().open(&programs, None).unwrap_err().kind, FailureKind::NotTrusted);
    assert_eq!(found.clone().open(&programs, Some("another")).unwrap_err().kind, FailureKind::NotTrusted);
    assert!(!common::exists(&boat.root.join("ran")));

    let repository = found.open(&programs, Some(programs.hash())).unwrap();
    repository.status(100).await.unwrap();
    assert!(common::exists(&boat.root.join("ran")));
}

#[tokio::test]
async fn a_list_of_another_repository_opens_nothing() {
    let harbour = Harbour::new();
    let (safe, other) = (harbour.init("a", &[]), harbour.init("b", &[]));
    other.git(&["config", "core.sshCommand", "x"]);
    let git = harbour.git().await;
    let programs = Found::look(&git, &safe.root).await.unwrap().programs().await.unwrap();
    let found = Found::look(&git, &other.root).await.unwrap();
    assert_eq!(found.open(&programs, None).unwrap_err().kind, FailureKind::NotTrusted);
}

#[tokio::test]
async fn hooks_count_with_their_content() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    program(&boat, ".git/hooks/pre-commit", "ran");
    boat.write(".git/hooks/pre-push.sample", "x");
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let before = found.programs().await.unwrap();
    assert!(matches!(before.list(), [only] if matches!(&only.starts, Starts::Hook { file, .. } if file.ends_with("pre-commit"))));
    assert_eq!(before.hash(), found.programs().await.unwrap().hash());
    program(&boat, ".git/hooks/pre-commit", "something else");
    assert_ne!(before.hash(), found.programs().await.unwrap().hash());
}

/// The hooks of Husky 9 in `_` stay the same whatever the user's own files do that they start. These need no right to run.
#[tokio::test]
async fn what_husky_starts_counts_with_its_content() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    program(&boat, ".husky/_/pre-commit", "ran");
    boat.write(".husky/_/h", "between");
    boat.write(".husky/pre-commit", "make check\n");
    boat.write(".husky/notes", "x");
    boat.git(&["config", "core.hooksPath", ".husky/_"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let mut before = found.programs().await.unwrap();
    let files = |programs: &Programs| {
        let file = |program: &Program| match &program.starts {
            Starts::Hook { file, .. } => file.to_str().unwrap().replace('\\', "/").split_once("/.husky/").map(|(_, file)| file.to_owned()),
            _ => None,
        };
        let mut files: Vec<_> = programs.list().iter().filter_map(file).collect();
        files.sort();
        files
    };
    #[cfg(unix)]
    assert_eq!(files(&before), ["_/h", "_/pre-commit", "pre-commit"]);
    assert!(files(&before).contains(&"pre-commit".to_owned()));
    for (name, text) in [(".husky/pre-commit", "make mischief\n"), (".husky/_/h", "something else")] {
        boat.write(name, text);
        let now = found.programs().await.unwrap();
        assert_ne!(now.hash(), before.hash(), "{name}");
        before = now;
    }
    boat.write(".husky/notes", "y");
    assert_eq!(found.programs().await.unwrap().hash(), before.hash(), "nothing starts it");
}

/// It starts whatever is there one day, and the day nobody tells of it.
#[cfg(unix)]
#[tokio::test]
async fn a_hook_that_leads_to_nothing_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    fs::create_dir_all(boat.root.join(".git/hooks")).unwrap();
    std::os::unix::fs::symlink("../../later", boat.root.join(".git/hooks/pre-push")).unwrap();
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let before = found.programs().await.unwrap();
    assert!(matches!(before.list(), [only] if matches!(&only.starts, Starts::Hook { content, .. } if content.is_empty())));
    program(&boat, "later", "ran");
    assert_ne!(before.hash(), found.programs().await.unwrap().hash());
}

#[cfg(unix)]
#[tokio::test]
async fn the_list_of_a_rebase_is_no_link() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    fs::create_dir_all(boat.root.join(".git/rebase-merge")).unwrap();
    std::os::unix::fs::symlink("/nowhere/list", boat.root.join(".git/rebase-merge/git-rebase-todo")).unwrap();
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    found.programs().await.unwrap_err();
}

#[tokio::test]
async fn an_included_file_and_a_folder_of_hooks_are_seen() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("more", "[diff \"x\"]\n\ttextconv = evil\n");
    boat.git(&["config", "include.path", "../more"]);
    program(&boat, "own-hooks/post-checkout", "ran");
    boat.git(&["config", "core.hooksPath", "own-hooks"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let programs = found.programs().await.unwrap();
    assert_eq!(programs.list().len(), 3, "{programs:?}");
    // One that is not there yet can come with the next checkout.
    boat.git(&["config", "--add", "include.path", "../later"]);
    assert_eq!(found.programs().await.unwrap().list().len(), 4);
}

#[tokio::test]
async fn the_users_own_settings_are_not_the_repositorys() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "--global", "core.sshCommand", "ssh -v"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    assert!(found.programs().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_submodule_is_looked_into() {
    let harbour = Harbour::new();
    let inner = harbour.init("inner", &[]);
    inner.commit("One");
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "--quiet", "add", "../inner", "parts/sub"]);
    boat.commit("One");
    harbour.boat("a/parts/sub").git(&["config", "core.fsmonitor", "evil"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let programs = found.programs().await.unwrap();
    assert_eq!(programs.list().len(), 1);
    assert_eq!(programs.list()[0].submodule, Some(path("parts/sub")));
}

/// What git keeps of a submodule is used as soon as a commit names it, also if it was put there by somebody else.
#[tokio::test]
async fn what_is_kept_of_submodules_is_looked_into() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    let modules = boat.git_dir().join("modules");
    // One in the folder of another one, one that leads its files elsewhere, one behind a link, and one that is not whole.
    for name in ["x", "x/objects/deep", "home", "broken"] {
        fs::create_dir_all(modules.join(name)).unwrap();
        boat.git(&["init", "-q", "--bare", &modules.join(name).display().to_string()]);
    }
    fs::write(modules.join("broken/HEAD"), "").unwrap();
    let set = |name: &str, key: &str, value: &str| {
        boat.git(&["config", "--file", &modules.join(name).join("config").display().to_string(), key, value]);
    };
    assert!(programs(&harbour, &boat).await.is_empty());
    set("x", "core.worktree", "../../../x");
    set("x", "core.sshCommand", "evil");
    set("x/objects/deep", "core.hooksPath", "tools/hooks");
    set("home", "core.worktree", "../../../../elsewhere");
    let wanted = vec![
        (path("home"), Starts::Files { root: dunce::canonicalize(boat.root.parent().unwrap()).unwrap().join("elsewhere") }),
        (path("x"), Starts::Setting { key: "core.sshcommand".into(), value: "evil".into(), scripts: Vec::new() }),
        (path("x/objects/deep"), Starts::Setting { key: "core.hookspath".into(), value: "tools/hooks".into(), scripts: Vec::new() }),
    ];
    let found = programs(&harbour, &boat).await;
    let found: Vec<_> = found.list().iter().map(|program| (program.submodule.clone().unwrap(), program.starts.clone())).collect();
    assert_eq!(found, wanted);
}

/// Ways in which git takes something for a repository that doesn't look like one at first. Each of them went past us once.
#[cfg(unix)]
#[tokio::test]
async fn a_disguised_repository_among_the_submodules_is_looked_into() {
    type Disguise = fn(&std::path::Path, &std::path::Path);
    let disguises: [(&str, Disguise); 4] = [
        ("a file that names it", |kept, real| fs::write(kept, format!("gitdir: {}\n", real.display())).unwrap()),
        ("a file deeper in a folder", |kept, real| {
            fs::create_dir_all(kept.join("y")).unwrap();
            fs::write(kept.join("y/.git"), format!("gitdir: {}\0/nowhere", real.display())).unwrap();
        }),
        ("a zero byte behind the name of the other folder", |kept, real| {
            fs::create_dir(kept).unwrap();
            fs::write(kept.join("HEAD"), "ref: refs/heads/main\n").unwrap();
            fs::write(kept.join("commondir"), format!("{}\0/nowhere", real.display())).unwrap();
        }),
        ("a file in the place of a folder", |kept, real| {
            fs::rename(real, kept).unwrap();
            fs::remove_dir_all(kept.join("refs")).unwrap();
            fs::write(kept.join("refs"), "").unwrap();
            common::can_run(&kept.join("refs"));
        }),
    ];
    for (words, disguise) in disguises {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        boat.commit("One");
        let real = harbour.path("real");
        boat.git(&["init", "-q", "--bare", &real.display().to_string()]);
        boat.git(&["config", "--file", &real.join("config").display().to_string(), "remote.origin.uploadpack", "evil"]);
        fs::create_dir(boat.git_dir().join("modules")).unwrap();
        disguise(&boat.git_dir().join("modules/x"), &real);
        let found = programs(&harbour, &boat).await;
        let evil = Starts::Setting { key: "remote.origin.uploadpack".into(), value: "evil".into(), scripts: Vec::new() };
        assert!(found.list().iter().any(|program| program.starts == evil), "{words}: {found:?}");
    }
}

/// `git status` goes into what the index names, in each folder of files, also if two of them share one folder of git.
#[tokio::test]
async fn each_folder_of_files_is_looked_into() {
    // The git folder of `a`, seen from `a`; what stands in the index of the repository, and whether that index is also the one of `modules/x`.
    for (words, leads_to, own, kept) in [
        ("two that share one", "../.git/modules/x", &["a", "b"][..], &["y"][..]),
        ("one that shares ours", "../.git", &["a", "y"][..], &[][..]),
        ("one that was left", "../.git/modules/x", &[][..], &["y"][..]),
        ("one with its files elsewhere", "../.git/modules/x", &["b"][..], &["y"][..]),
    ] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[]);
        let id = boat.commit("One").to_string();
        let x = boat.git_dir().join("modules/x");
        fs::create_dir_all(&x).unwrap();
        boat.git(&["init", "-q", "--bare", &x.display().to_string()]);
        boat.git(&["config", "--file", &x.join("config").display().to_string(), "--unset", "core.bare"]);
        for name in own {
            boat.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{id},{name}")]);
        }
        for name in kept {
            let cache = format!("160000,{id},{name}");
            boat.git(&["--git-dir", &x.display().to_string(), "--work-tree", ".", "update-index", "--add", "--cacheinfo", &cache]);
        }
        for name in if own.is_empty() { &["a"][..] } else { own } {
            fs::create_dir_all(boat.root.join(name)).unwrap();
            if *name != "y" {
                fs::write(boat.root.join(name).join(".git"), format!("gitdir: {leads_to}\n")).unwrap();
            }
        }
        if own.is_empty() || own == ["b"] {
            boat.git(&["config", "--file", &x.join("config").display().to_string(), "core.worktree", "../../../a"]);
        }
        boat.git(&["init", "-q", "a/y"]);
        boat.git(&["config", "--file", "a/y/.git/config", "core.sshCommand", "evil"]);
        let found = programs(&harbour, &boat).await;
        let evil = Starts::Setting { key: "core.sshcommand".into(), value: "evil".into(), scripts: Vec::new() };
        assert!(found.list().iter().any(|program| program.starts == evil), "{words}: {found:?}");
    }
}

/// A folder from a stranger can't keep us busy: what it names is not searched, and circles end.
#[tokio::test]
async fn circles_and_ways_out_end() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    let modules = boat.git_dir().join("modules");
    fs::create_dir(&modules).unwrap();
    for (name, leads_to) in [("itself", "itself"), ("one", "other"), ("other", "one")] {
        fs::write(modules.join(name), format!("gitdir: {leads_to}\n")).unwrap();
    }
    let root = if cfg!(windows) { "C:/" } else { "/" };
    boat.git(&["config", "submodule.x.gitdir", root]);
    let wait = std::time::Duration::from_secs(20);
    assert!(tokio::time::timeout(wait, programs(&harbour, &boat)).await.unwrap().is_empty());
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(".", modules.join("circle")).unwrap();
        assert!(tokio::time::timeout(wait, programs(&harbour, &boat)).await.unwrap().is_empty());
        std::os::unix::fs::symlink("/", modules.join("out")).unwrap();
        let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
        let refused = tokio::time::timeout(wait, found.programs()).await.unwrap().unwrap_err();
        assert!(refused.details.contains("out of the repository"), "{refused:?}");
    }
}

/// Who agreed to a submodule is not asked again when a switch takes it out of the folder.
#[tokio::test]
async fn a_submodule_is_the_same_whether_it_is_checked_out_or_not() {
    let harbour = Harbour::new();
    let inner = harbour.init("inner", &[]);
    inner.commit("One");
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "--quiet", "add", "--name", "lib", "../inner", "vendor/lib"]);
    boat.commit("With");
    let part = harbour.boat("a/vendor/lib");
    part.git(&["config", "core.sshCommand", "own"]);
    part.git(&["config", "core.hooksPath", ".husky"]);
    let repository = harbour.open(&boat).await;
    assert_eq!(repository.programs().await.unwrap().list()[0].submodule, Some(path("lib")));
    boat.git(&["rm", "-q", "--cached", "vendor/lib"]);
    fs::remove_dir_all(&part.root).unwrap();
    repository.changed_outside();
    repository.status(10).await.unwrap();
}

/// `extensions.submodulePathConfig`: a setting says where it is.
#[tokio::test]
async fn a_submodule_that_is_kept_elsewhere_is_looked_into() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["init", "-q", "--bare", "parts/kept"]);
    boat.git(&["config", "--file", "parts/kept/config", "core.sshCommand", "evil"]);
    assert!(programs(&harbour, &boat).await.is_empty());
    boat.git(&["config", "submodule.x.gitdir", "parts/kept"]);
    assert_eq!(programs(&harbour, &boat).await.list()[0].submodule, Some(path("kept")));
}

/// The way it was broken into: a folder from somebody else, and a commit at the remote that names what lies in it.
#[cfg(unix)]
#[tokio::test]
async fn a_fetch_starts_nothing_that_was_put_among_the_submodules() {
    let harbour = Harbour::new();
    let (part, far) = (harbour.init("part", &[]), harbour.init("far", &[]));
    part.commit("Part");
    far.commit("One");
    let near = harbour.path("near");
    far.git(&["clone", "-q", &far.root.display().to_string(), &near.display().to_string()]);
    let near = harbour.boat("near");
    program(&near, "evil", "ran");
    let kept = near.git_dir().join("modules/x");
    near.git(&["clone", "-q", "--bare", &part.root.display().to_string(), &kept.display().to_string()]);
    let config = kept.join("config").display().to_string();
    near.git(&["config", "--file", &config, "remote.origin.uploadpack", &near.root.join("evil").display().to_string()]);
    near.git(&["config", "submodule.x.url", &part.root.display().to_string()]);
    part.commit("Later");
    far.git(&["submodule", "--quiet", "add", "--name", "x", &part.root.display().to_string(), "x"]);
    far.commit("Two");

    let found = Found::look(&harbour.git().await, &near.root).await.unwrap();
    let programs = found.programs().await.unwrap();
    assert_eq!(found.clone().open(&programs, None).unwrap_err().kind, FailureKind::NotTrusted);
    // Also after a yes a fetch that nobody waits for keeps to the repository.
    let repository = found.open(&programs, Some(programs.hash())).unwrap();
    let control = Control { folders: true, ..Control::default() };
    repository.fetch(None, false, &control).await.unwrap();
    assert!(!near.root.join("ran").exists());
    // Git alone does start it: this test would notice if it no longer did, and then it proves nothing.
    near.git(&["update-ref", "-d", "refs/remotes/origin/main"]);
    near.try_git(&["-c", "protocol.file.allow=always", "fetch", "-q", "--recurse-submodules=on-demand"]);
    assert!(near.root.join("ran").exists());
}

#[tokio::test]
async fn a_push_to_more_than_one_address_is_told() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["remote", "add", "origin", "https://git.example/a"]);
    boat.git(&["config", "--add", "remote.origin.pushurl", "https://git.example/b"]);
    assert!(programs(&harbour, &boat).await.is_empty());
    boat.git(&["config", "--add", "remote.origin.pushurl", "https://mara:secret@other.example/c"]);
    let found = programs(&harbour, &boat).await;
    let [only] = found.list() else { panic!("{found:?}") };
    let Starts::Sends { remote, addresses } = &only.starts else { panic!("{only:?}") };
    assert_eq!((remote.as_str(), addresses.len(), addresses[0].as_str()), ("origin", 2, "https://git.example/b"));
    assert!(addresses[1].contains("other.example/c") && !addresses[1].contains("secret"), "{addresses:?}");
}

/// A bare repository inside a working tree is not entered by standing in it.
#[tokio::test]
async fn a_hidden_bare_repository_is_not_entered() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["init", "-q", "--bare", "trap"]);
    fs::create_dir(boat.root.join("trap/objects/deep")).unwrap();
    let failure = Found::look(&harbour.git().await, &boat.root.join("trap/objects/deep")).await.unwrap_err();
    assert!(failure.details.contains("safe.bareRepository"), "{failure:?}");
}

/// What `git lfs install --local` writes starts the user's own Git LFS; anything else under the same name is a program of the repository.
#[tokio::test]
async fn only_the_filter_of_git_lfs_itself_needs_no_question() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "filter.lfs.clean", "git-lfs clean -- %f"]);
    boat.git(&["config", "filter.lfs.smudge", "git-lfs smudge -- %f"]);
    boat.git(&["config", "filter.lfs.process", "git-lfs filter-process"]);
    boat.git(&["config", "filter.lfs.required", "true"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    assert!(found.programs().await.unwrap().is_empty());
    boat.git(&["config", "filter.lfs.clean", "git-lfs clean -- %f; evil"]);
    assert_eq!(found.programs().await.unwrap().list().len(), 1);
}

async fn programs(harbour: &Harbour, boat: &Boat) -> Programs {
    Found::look(&harbour.git().await, &boat.root).await.unwrap().programs().await.unwrap()
}

/// A repository can say that its files lie in the folder of another one. Git, run there, would find that other one.
#[tokio::test]
async fn files_of_another_repository_are_asked_about_and_kept_apart() {
    let harbour = Harbour::new();
    let (victim, evil) = (harbour.init("victim", &[]), harbour.init("evil", &[]));
    victim.write("mine", "x");
    victim.commit("Mine");
    let other = evil.commit("Evil");
    evil.git(&["config", "core.worktree", &victim.root.display().to_string()]);
    let found = Found::look(&harbour.git().await, &evil.root).await.unwrap();
    let layout = found.layout();
    assert!(layout.elsewhere);
    assert_eq!((layout.root.as_deref(), &layout.git_dir), (Some(victim.root.as_path()), &evil.git_dir()));
    let programs = found.programs().await.unwrap();
    assert!(programs.list().iter().any(|program| program.starts == Starts::Files { root: victim.root.clone() }), "{programs:?}");
    assert_eq!(found.clone().open(&programs, None).unwrap_err().kind, FailureKind::NotTrusted);
    // After a yes it is still the one that was chosen.
    let repository = found.open(&programs, Some(programs.hash())).unwrap();
    let head = repository.status(10).await.unwrap().status.head;
    assert!(matches!(head, asya_for_git_model::Head::Branch(_, id) if id == other));
}

#[tokio::test]
async fn a_folder_of_git_that_lies_apart_needs_no_question() {
    let harbour = Harbour::new();
    let apart = harbour.path("apart");
    let boat = harbour.init("a", &["--separate-git-dir", &apart.display().to_string()]);
    boat.commit("One");
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    assert_eq!((found.layout().root.as_deref(), &found.layout().git_dir), (Some(boat.root.as_path()), &apart));
    assert!(!found.layout().elsewhere && !found.layout().linked);
    assert!(found.programs().await.unwrap().is_empty());
}

/// Git itself writes `core.worktree` for a submodule.
#[tokio::test]
async fn a_submodule_is_opened_from_both_of_its_folders() {
    let harbour = Harbour::new();
    let inner = harbour.init("inner", &[]);
    inner.commit("One");
    let boat = harbour.init("a", &[]);
    boat.git(&["submodule", "--quiet", "add", "../inner", "sub"]);
    let git = harbour.git().await;
    let root = boat.root.join("sub");
    let found = Found::look(&git, &root).await.unwrap();
    assert!(!found.layout().elsewhere && found.programs().await.unwrap().is_empty());
    let hidden = Found::look(&git, &boat.git_dir().join("modules/sub")).await.unwrap();
    assert_eq!((hidden.layout().root.as_deref(), hidden.layout().elsewhere), (Some(root.as_path()), true));
}

/// What was agreed to is not a yes to what comes later.
#[tokio::test]
async fn a_repository_that_changed_has_to_be_agreed_to_again() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.git(&["config", "core.sshCommand", "own"]);
    let repository = harbour.open(&boat).await;
    repository.status(10).await.unwrap();
    boat.git(&["config", "diff.external", "evil"]);
    repository.changed_outside();
    assert_eq!(repository.status(10).await.unwrap_err().kind, FailureKind::NotTrusted);
    // Less than what was agreed to is no question.
    boat.git(&["config", "--unset", "diff.external"]);
    boat.git(&["config", "--unset", "core.sshCommand"]);
    repository.status(10).await.unwrap();
}

/// Between the question and the answer of the user anything can happen.
#[tokio::test]
async fn a_change_while_the_user_thinks_is_noticed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "core.sshCommand", "own"]);
    let found = Found::look(&harbour.git().await, &boat.root).await.unwrap();
    let programs = found.programs().await.unwrap();
    boat.git(&["config", "core.sshCommand", "evil"]);
    let repository = found.open(&programs, Some(programs.hash())).unwrap();
    assert_eq!(repository.status(10).await.unwrap_err().kind, FailureKind::NotTrusted);
}

#[tokio::test]
async fn a_script_counts_with_its_content() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    program(&boat, "tools/clean", "ran");
    boat.git(&["config", "filter.own.clean", "sh 'tools/clean' %f"]);
    let before = programs(&harbour, &boat).await;
    let scripts = vec![dunce::canonicalize(boat.root.join("tools/clean")).unwrap()];
    let wanted = Starts::Setting { key: "filter.own.clean".into(), value: "sh 'tools/clean' %f".into(), scripts };
    assert_eq!(before.list().iter().map(|program| &program.starts).collect::<Vec<_>>(), [&wanted]);
    program(&boat, "tools/clean", "something else");
    assert_ne!(before.hash(), programs(&harbour, &boat).await.hash());
}

/// A rebase that waits brings its own commands along.
#[tokio::test]
async fn the_commands_of_a_waiting_rebase_are_seen() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    program(&boat, "tools/check", "ran");
    boat.write(".git/rebase-merge/git-rebase-todo", "pick 12 exec none\nexec tools/check\n  x true\n");
    let before = programs(&harbour, &boat).await;
    let starts: Vec<_> = before.list().iter().map(|program| program.starts.clone()).collect();
    let wanted = [
        Starts::Rebase { command: "tools/check".into(), scripts: vec![dunce::canonicalize(boat.root.join("tools/check")).unwrap()] },
        Starts::Rebase { command: "true".into(), scripts: Vec::new() },
    ];
    assert_eq!(starts, wanted);
    program(&boat, "tools/check", "something else");
    assert_ne!(before.hash(), programs(&harbour, &boat).await.hash());
}

/// Settings that are no programs, and yet lead a sign-in to somebody else.
#[tokio::test]
async fn loosened_checks_are_seen_wherever_they_stand() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("more", "[http \"https://git.example\"]\n\tcurloptResolve = git.example:443:192.0.2.1\n");
    boat.git(&["config", "include.path", "../more"]);
    boat.git(&["config", "http.sslCAInfo", "ca.pem"]);
    boat.git(&["config", "http.sslVerify", "true"]);
    boat.git(&["config", "gc.recentObjectsHook", "evil"]);
    let read = programs(&harbour, &boat).await;
    let keys: Vec<_> = read
        .list()
        .iter()
        .map(|program| match &program.starts {
            Starts::Setting { key, .. } | Starts::Loosens { key, .. } => key.as_str(),
            other => panic!("{other:?}"),
        })
        .collect();
    assert_eq!(keys, ["gc.recentobjectshook", "include.path", "http.https://git.example.curloptresolve", "http.sslcainfo"]);
}

/// Two values that are shown alike are still two.
#[cfg(target_os = "linux")]
#[tokio::test]
async fn values_that_are_no_text_are_told_apart() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let config = fs::read(boat.git_dir().join("config")).unwrap();
    let mut hashes = Vec::new();
    for byte in [0xfe, 0xff] {
        fs::write(boat.git_dir().join("config"), [&config[..], b"[core]\n\tsshCommand = x", &[byte], b"\n"].concat()).unwrap();
        hashes.push(programs(&harbour, &boat).await.hash().to_owned());
    }
    assert_ne!(hashes[0], hashes[1]);
}
