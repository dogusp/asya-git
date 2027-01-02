//! Git LFS itself, from the first file to a clone. A folder is the server: Git LFS brings a program of its own for that.

#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use std::{
    ffi::{OsStr, OsString},
    fs,
    os::unix::{
        ffi::OsStrExt as _,
        fs::{PermissionsExt as _, symlink},
    },
    path::{Path, PathBuf},
    time::{Duration, SystemTime},
};

use asya_for_git_git::{CloneRequest, Control, Ignored, Part, Push, Repository};
use asya_for_git_model::{Failure, FailureKind, RemoteAddress, RemoteName, RepoPath, TagName};
use common::{Boat, Harbour, branch, changes, chosen, commit, contents, exists, hook, kind, path, read, request, shut, status};

const NOTE: &str = "version https://git-lfs.github.com/spec/v1\n";

const TO_LFS: &str = " filter=lfs diff=lfs merge=lfs -text";

fn folders() -> Control {
    Control { folders: true, ..Control::default() }
}

fn film(byte: u8) -> Vec<u8> {
    vec![byte; 3 << 20]
}

fn push() -> Push {
    Push {
        remote: RemoteName::new("origin").unwrap(),
        branch: Some((branch("main"), branch("main"))),
        follow: true,
        tags: Vec::new(),
        force: None,
        hooks: true,
    }
}

async fn track(repository: &Repository, what: &[Ignored], files: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
    repository.track_large_files(what, files, &Control::default()).await
}

fn psd() -> [Ignored; 1] {
    [Ignored::Ending("psd".into())]
}

/// Git LFS is not set up in this repository: no filter, and none of its hooks.
fn is_without_lfs(boat: &Boat) -> bool {
    let hooks = boat.git_dir().join("hooks");
    let calls = |name: &str| fs::read_to_string(hooks.join(name)).is_ok_and(|text| text.contains("git lfs"));
    !boat.try_git(&["config", "--local", "--get-regexp", "^filter"]).status.success()
        && !["pre-push", "post-checkout", "post-commit", "post-merge"].into_iter().any(calls)
}

fn files_below(folder: &Path) -> Vec<PathBuf> {
    let inside = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    inside.flat_map(|place| if place.is_dir() { files_below(&place) } else { vec![place] }).collect()
}

/// What the index has of a file.
fn staged(boat: &Boat, path: &RepoPath) -> Vec<u8> {
    let mut name = OsString::from(":");
    name.push(OsStr::from_bytes(path.as_bytes()));
    let output = boat.try_git(&[OsStr::new("cat-file"), OsStr::new("blob"), name.as_os_str()]);
    assert!(output.status.success(), "{path}");
    output.stdout
}

/// Git compares the contents of files that are as new as its index. These are older, as after a day of work.
fn write_long_ago(boat: &Boat, name: &str, content: &str) {
    boat.write(name, content);
    let file = fs::File::options().write(true).open(boat.root.join(name)).unwrap();
    file.set_modified(SystemTime::now() - Duration::from_hours(24)).unwrap();
}

/// A repository whose films Git LFS keeps, with one of them at the server too.
async fn fleet(harbour: &Harbour) -> Boat {
    harbour.init("server", &["--bare"]);
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.git(&["remote", "add", "origin", harbour.path("server").to_str().unwrap()]);
    let repository = harbour.open(&boat).await;
    assert_eq!(track(&repository, &[Ignored::Ending("film".into())], &[]).await.unwrap(), []);
    assert!(repository.programs_with_lfs().await.unwrap().is_some(), "there is nothing but what Git LFS brought");
    let repository = harbour.open(&boat).await;
    boat.write("a b.film", film(1));
    let large = [path("a b.film"), path("a")];
    assert_eq!(repository.kept_in_lfs(&large).await.unwrap(), [path("a b.film")]);
    commit(&repository, "Film", &["a b.film", ".gitattributes"]).await.unwrap();
    assert!(boat.git(&["cat-file", "blob", "HEAD:a b.film"]).starts_with(NOTE));
    assert_eq!(status(&repository).await.changes, []);
    repository.push(&push(), &folders()).await.unwrap();
    assert_eq!(contents(&harbour.path("server/lfs/objects")), [film(1)]);
    boat
}

#[tokio::test]
async fn a_clone_has_the_large_files() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    // What the user's own `git lfs install` does.
    boat.git(&["lfs", "install", "--skip-repo"]);
    let request = CloneRequest {
        address: RemoteAddress::parse(harbour.path("server").to_str().unwrap()).unwrap(),
        folder: harbour.path("clone"),
        branch: None,
        submodules: true,
    };
    harbour.git().await.clone_repository(&request, &folders()).await.unwrap();
    let clone = harbour.boat("clone");
    assert_eq!(fs::read(clone.root.join("a b.film")).unwrap(), film(1));
    assert_eq!(status(&harbour.open(&clone).await).await.changes, []);
}

#[tokio::test]
async fn large_files_that_are_not_here_are_fetched_on_a_wish() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    // Without Git LFS in the user's configuration only its notes come.
    boat.git(&["clone", "-q", harbour.path("server").to_str().unwrap(), harbour.path("clone").to_str().unwrap()]);
    let clone = harbour.boat("clone");
    assert!(read(&clone, "a b.film").starts_with(NOTE));
    let named = [path("a b.film")];
    assert_eq!(harbour.open(&clone).await.kept_in_lfs(&named).await.unwrap(), [], "the attribute alone keeps nothing");
    let repository = harbour.open(&clone).await;
    repository.pull_large_files(&folders()).await.unwrap();
    assert_eq!(fs::read(clone.root.join("a b.film")).unwrap(), film(1));
    assert_eq!(status(&repository).await.changes, []);
    // From now on it is kept here too, or the next commit would have the film itself.
    assert_eq!(repository.kept_in_lfs(&named).await.unwrap(), named);
}

#[tokio::test]
async fn a_kept_large_file_is_saved_whole_or_told() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    let repository = harbour.open(&boat).await;
    boat.write("a b.film", film(2));
    boat.git(&["stash", "push", "-q"]);
    let number = repository.drop_stash(&boat.id("stash@{0}"), &Control::default()).await.unwrap();
    let kept = repository.kept(number).await.unwrap();
    let file = kept.files.iter().find(|file| file.path == path("a b.film")).unwrap();
    let folder = harbour.path("copies");
    fs::create_dir(&folder).unwrap();
    repository.save_kept(number, file, &folder.join("film")).await.unwrap();
    assert_eq!(fs::read(folder.join("film")).unwrap(), film(2));
    boat.git(&["config", "lfs.fetchexclude", "*"]);
    repository.save_kept(number, file, &folder.join("not fetched")).await.unwrap();
    assert_eq!(fs::read(folder.join("not fetched")).unwrap(), film(2));

    // It never was at the server, and here it is gone too.
    fs::remove_dir_all(boat.git_dir().join("lfs/objects")).unwrap();
    let missing = repository.save_kept(number, file, &folder.join("again")).await;
    assert_eq!(kind(missing), FailureKind::LargeFileMissing(path("a b.film")));
    assert_eq!(contents(&folder), [film(2), film(2)], "nothing else is left there");
}

/// Each is a line of `.gitattributes` about the file at the root and no other, whatever its name would mean there.
#[tokio::test]
async fn a_name_is_never_a_pattern_or_a_second_line() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let names: [&[u8]; 19] = [
        b"raft",
        b"a b",
        b" a",
        b"a ",
        b"#a",
        b"!a",
        b"\"a\"",
        b"a\"b",
        b"a[b]c",
        b"*",
        b"a*b",
        b"a?b",
        b"a\\b",
        b"a\\",
        b"a\n* filter=evil",
        b"a\r",
        b"a\tb",
        b"\xff\xfe",
        b"[attr]x",
    ];
    let wanted: Vec<_> = names.iter().map(|name| RepoPath::new(*name).unwrap()).collect();
    let deeper = names.iter().map(|name| RepoPath::new([&b"deep/"[..], *name].concat()).unwrap());
    let others: Vec<_> = deeper.chain(["aXb", "abc", "evil", "x"].map(path)).collect();
    fs::create_dir(boat.root.join("deep")).unwrap();
    for file in wanted.iter().chain(&others) {
        fs::write(boat.root.join(OsStr::from_bytes(file.as_bytes())), "a picture\n").unwrap();
    }
    let what: Vec<_> = wanted.iter().cloned().map(Ignored::File).collect();
    assert_eq!(track(&harbour.open(&boat).await, &what, &wanted).await.unwrap(), []);

    let written = fs::read(boat.root.join(".gitattributes")).unwrap();
    assert_eq!(written.split(|&byte| byte == b'\n').filter(|line| !line.is_empty()).count(), names.len());
    let repository = harbour.open(&boat).await;
    let all = [&wanted[..], &others].concat();
    assert_eq!(repository.kept_in_lfs(&all).await.unwrap(), wanted);
    boat.git(&["add", "--all"]);
    for file in &wanted {
        assert!(staged(&boat, file).starts_with(NOTE.as_bytes()), "{file}");
    }
    for file in &others {
        assert_eq!(staged(&boat, file), b"a picture\n", "{file}");
    }
    // Once more changes nothing.
    track(&repository, &what, &wanted).await.unwrap();
    assert_eq!(fs::read(boat.root.join(".gitattributes")).unwrap(), written);
}

#[tokio::test]
async fn nothing_is_written_through_a_link_or_over_a_folder() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let (outside, place) = (harbour.path("outside"), boat.root.join(".gitattributes"));
    fs::write(&outside, "theirs\n").unwrap();
    for target in [&outside, &harbour.path("nothing")] {
        symlink(target, &place).unwrap();
        let failure = track(&harbour.open(&boat).await, &psd(), &[]).await;
        assert_eq!(kind(failure), FailureKind::AccessDenied(place.clone()));
        fs::remove_file(&place).unwrap();
    }
    assert_eq!(fs::read_to_string(&outside).unwrap(), "theirs\n");
    assert!(!exists(&harbour.path("nothing")));

    fs::create_dir(&place).unwrap();
    assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), FailureKind::AccessDenied(place.clone()));
    fs::remove_dir(&place).unwrap();

    // Git LFS itself would make its hook where this one leads.
    let hook = boat.git_dir().join("hooks/post-merge");
    fs::create_dir_all(hook.parent().unwrap()).unwrap();
    symlink(harbour.path("nothing"), &hook).unwrap();
    assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), FailureKind::AccessDenied(hook));
    assert!(!exists(&harbour.path("nothing")) && !exists(&place) && is_without_lfs(&boat));
}

#[tokio::test]
async fn what_stands_in_the_file_of_attributes_stays() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for (old, end) in [("*.a text\r\n*.b text", "\r\n"), ("*.a text", "\n"), ("*.a text\n", "\n"), ("", "\n")] {
        boat.write(".gitattributes", old);
        track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
        let between = if old.is_empty() || old.ends_with('\n') { "" } else { end };
        assert_eq!(read(&boat, ".gitattributes"), format!("{old}{between}*.psd{TO_LFS}{end}"));
    }
    // It is deleted here and not in the commit, so Git goes by that one: a new one that forgot its lines would change more than was asked for.
    boat.write(".gitattributes", "*.a text\n");
    boat.commit("One");
    fs::remove_file(boat.root.join(".gitattributes")).unwrap();
    track(&harbour.open(&boat).await, &psd(), &[]).await.unwrap();
    assert_eq!(read(&boat, ".gitattributes"), format!("*.a text\n*.psd{TO_LFS}\n"));
}

/// The user would be told that Git LFS keeps the file, and it would go into the commit whole.
#[tokio::test]
async fn an_attribute_that_counts_more_is_told_and_nothing_stays_half_done() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("art/.gitattributes", "*.psd -filter\n");
    let bow = [path("art/bow.psd")];
    let out = || FailureKind::KeptOutOfLfs(bow[0].clone());
    for what in [Ignored::Ending("psd".into()), Ignored::File(bow[0].clone())] {
        assert_eq!(kind(track(&harbour.open(&boat).await, &[what], &bow).await), out());
        assert!(!exists(&boat.root.join(".gitattributes")) && is_without_lfs(&boat));
    }
    fs::remove_file(boat.root.join("art/.gitattributes")).unwrap();

    // Our line stands there, and a later one takes it back.
    let old = format!("*.psd{TO_LFS}\n*.psd -filter");
    boat.write(".gitattributes", &old);
    assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &bow).await), out());
    assert_eq!(read(&boat, ".gitattributes"), old);
    // Another line is added and taken out again.
    assert_eq!(kind(track(&harbour.open(&boat).await, &[Ignored::Ending("film".into())], &bow).await), out());
    assert_eq!(read(&boat, ".gitattributes"), old);
    assert!(is_without_lfs(&boat));
}

#[tokio::test]
async fn files_that_git_reads_itself_are_not_given_away() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a/.gitignore", "x\n");
    boat.commit("One");
    for what in [Ignored::File(path(".gitattributes")), Ignored::Ending("gitattributes".into()), Ignored::Folder(path("a"))] {
        let failure = track(&harbour.open(&boat).await, std::slice::from_ref(&what), &[]).await.unwrap_err();
        assert!(failure.details.contains("read by Git itself"), "{what:?}: {failure:?}");
        assert!(!exists(&boat.root.join(".gitattributes")) && is_without_lfs(&boat), "{what:?}");
    }
}

#[tokio::test]
async fn a_folder_nobody_may_write_in_leaves_nothing_half_done() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let repository = harbour.open(&boat).await;
    let Some(shut) = shut(&boat.root) else { return };
    assert_eq!(kind(track(&repository, &psd(), &[]).await), FailureKind::AccessDenied(boat.root.join(".gitattributes")));
    drop(shut);
    assert!(is_without_lfs(&boat));
}

/// Without a `pre-push` that calls Git LFS only the notes would reach the server.
#[tokio::test]
async fn a_hook_of_the_user_is_never_written_over() {
    let harbour = Harbour::new();
    let hook_of = |boat: &Boat, name: &str| fs::read_to_string(boat.git_dir().join("hooks").join(name)).unwrap();

    let boat = harbour.init("a", &[]);
    hook(&boat, "pre-push", "# no lfs yet\necho mine");
    let failure = track(&harbour.open(&boat).await, &psd(), &[]).await;
    assert_eq!(kind(failure), FailureKind::HookWithoutLfs(boat.git_dir().join("hooks/pre-push")));
    assert!(!exists(&boat.root.join(".gitattributes")) && is_without_lfs(&boat));
    assert_eq!(hook_of(&boat, "pre-push"), "#!/bin/sh\n# no lfs yet\necho mine\n");

    hook(&boat, "pre-push", "echo mine\ngit lfs pre-push \"$@\"");
    let repository = harbour.open(&boat).await;
    track(&repository, &psd(), &[path("bow.psd")]).await.unwrap();
    assert!(repository.programs_with_lfs().await.unwrap().is_some());
    assert_eq!(hook_of(&boat, "pre-push"), "#!/bin/sh\necho mine\ngit lfs pre-push \"$@\"\n");
    assert!(read(&boat, ".gitattributes").starts_with("*.psd filter=lfs"));

    // Another one of theirs is in nobody's way: what sends the contents is there.
    let boat = harbour.init("b", &[]);
    hook(&boat, "post-merge", "echo mine");
    track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
    assert_eq!(hook_of(&boat, "post-merge"), "#!/bin/sh\necho mine\n");
    assert!(hook_of(&boat, "pre-push").contains("git lfs pre-push"));
}

/// The letters stand in these, and nothing is sent. Git passes over a hook that may not run.
#[tokio::test]
async fn only_a_hook_that_runs_and_calls_git_lfs_counts() {
    let harbour = Harbour::new();
    for (name, script) in [("a", "./selfsign.sh"), ("b", "git lfs version"), ("c", "echo \"no lfs\"")] {
        let boat = harbour.init(name, &[]);
        hook(&boat, "pre-push", script);
        let place = boat.git_dir().join("hooks/pre-push");
        let before = fs::read(&place).unwrap();
        assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), FailureKind::HookWithoutLfs(place.clone()), "{script}");
        assert_eq!(fs::read(&place).unwrap(), before);
        assert!(
            !exists(&boat.root.join(".gitattributes"))
                && boat.git(&["config", "--local", "--list"]).lines().all(|line| !line.contains("lfs"))
        );
    }
    let boat = harbour.init("d", &[]);
    for script in ["git lfs pre-push \"$@\"", ""] {
        hook(&boat, "pre-push", script);
        let place = boat.git_dir().join("hooks/pre-push");
        if script.is_empty() {
            fs::write(&place, "").unwrap();
        }
        fs::set_permissions(&place, fs::Permissions::from_mode(0o644)).unwrap();
        assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), FailureKind::HookIsOff(place.clone()), "{script}");
        assert!(!exists(&boat.root.join(".gitattributes")));
        fs::set_permissions(&place, fs::Permissions::from_mode(0o755)).unwrap();
        track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
        assert!(fs::read_to_string(&place).unwrap().contains("git lfs pre-push"));
        fs::remove_file(boat.root.join(".gitattributes")).unwrap();
    }
}

/// Git LFS would write its hooks into a folder that the user has for all repositories, or among the files of this one.
#[tokio::test]
async fn no_hook_is_written_outside_of_the_repository() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let (outside, tree) = (harbour.path("hooks of all"), boat.root.join("tools/hooks"));
    for folder in [&outside, &tree] {
        fs::create_dir_all(folder).unwrap();
        boat.git(&["config", "core.hooksPath", folder.to_str().unwrap()]);
        let of = |place: &Path| fs::read_dir(place).unwrap().count();
        assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), FailureKind::HooksElsewhere(folder.clone()));
        assert!(of(folder) == 0 && !exists(&boat.root.join(".gitattributes")) && is_without_lfs(&boat));
        // What the message asks for.
        let own = folder.join("pre-push");
        fs::write(&own, "#!/bin/sh\ngit lfs pre-push \"$@\"\n").unwrap();
        fs::set_permissions(&own, fs::Permissions::from_mode(0o755)).unwrap();
        track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
        assert_eq!(of(folder), 1, "no other hook is made there");
        fs::remove_file(boat.root.join(".gitattributes")).unwrap();
        boat.git(&["config", "--remove-section", "filter.lfs"]);
    }
    // The same by a link. What is told is the folder it leads to.
    let boat = harbour.init("b", &[]);
    let (hooks, linked) = (boat.git_dir().join("hooks"), harbour.path("linked"));
    fs::create_dir(&linked).unwrap();
    if exists(&hooks) {
        fs::remove_dir_all(&hooks).unwrap();
    }
    symlink(&linked, &hooks).unwrap();
    assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), FailureKind::HooksElsewhere(linked.canonicalize().unwrap()));
    assert_eq!(fs::read_dir(&linked).unwrap().count(), 0);
}

/// Husky 9 puts a wrapper into `.husky/_`; what the user writes stands beside that folder.
#[tokio::test]
async fn the_users_own_file_behind_husky_is_named_and_recognised() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".husky/_/h", "#!/usr/bin/env sh\ns=$(dirname \"$(dirname \"$0\")\")/$(basename \"$0\")\nsh -e \"$s\" \"$@\"\n");
    boat.write(".husky/_/pre-push", "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"");
    fs::set_permissions(boat.root.join(".husky/_/pre-push"), fs::Permissions::from_mode(0o755)).unwrap();
    boat.git(&["config", "core.hooksPath", ".husky/_"]);
    let own = boat.root.join(".husky/pre-push");
    let named = || FailureKind::HookWithoutLfs(own.clone());
    assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), named());
    boat.write(".husky/pre-push", "npm test\n");
    assert_eq!(kind(track(&harbour.open(&boat).await, &psd(), &[]).await), named());
    boat.write(".husky/pre-push", "npm test\ngit lfs pre-push \"$@\"\n");
    track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
    assert_eq!(fs::read_dir(boat.root.join(".husky/_")).unwrap().count(), 2);
    assert!(boat.git(&["config", "--local", "--get-regexp", "^filter"]).contains("lfs"));
}

/// Who leaves the hooks out means their own. The server would have notes of films that it never saw.
#[tokio::test]
async fn a_push_without_hooks_sends_the_contents_too() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    hook(&boat, "pre-push", "echo x >> ran\ngit lfs pre-push \"$@\"\nexit 1");
    boat.write(".git/info/exclude", "ran\n");
    let repository = harbour.open(&boat).await;
    let at_server = || contents(&harbour.path("server/lfs/objects"));
    let quiet = || Push { hooks: false, ..push() };
    boat.write("a b.film", film(2));
    commit(&repository, "Second", &["a b.film"]).await.unwrap();
    repository.push(&quiet(), &folders()).await.unwrap();
    assert!(at_server().contains(&film(2)) && !exists(&boat.root.join("ran")));
    assert_eq!(harbour.boat("server").id("main"), boat.id("main"));

    boat.write("a b.film", film(3));
    commit(&repository, "Third", &["a b.film"]).await.unwrap();
    boat.git(&["tag", "v3"]);
    let tags = vec![TagName::new("v3").unwrap()];
    repository.push(&Push { branch: None, follow: false, tags, ..quiet() }, &folders()).await.unwrap();
    assert!(at_server().contains(&film(3)) && !exists(&boat.root.join("ran")));

    // Something is missing here too, so nobody would ever get it: the branch stays here then.
    boat.write("a b.film", film(4));
    commit(&repository, "Fourth", &["a b.film"]).await.unwrap();
    let there = harbour.boat("server").id("main");
    for object in files_below(&boat.git_dir().join("lfs/objects")) {
        fs::remove_file(object).unwrap();
    }
    // Older versions of Git LFS take the content from the file again if it still is there.
    boat.write("a b.film", film(5));
    assert!(repository.push(&quiet(), &folders()).await.is_err());
    assert_eq!(harbour.boat("server").id("main"), there);
}

/// Where Git LFS is not used, a push without hooks does not need it.
#[tokio::test]
async fn a_push_without_hooks_starts_no_git_lfs_where_none_is_used() {
    let harbour = Harbour::new();
    harbour.init("server", &["--bare"]);
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["remote", "add", "origin", harbour.path("server").to_str().unwrap()]);
    hook(&boat, "pre-push", "exit 1");
    harbour.open(&boat).await.push(&Push { hooks: false, ..push() }, &folders()).await.unwrap();
    assert_eq!(harbour.boat("server").id("main"), first);
    assert!(!exists(&boat.git_dir().join("lfs")), "Git LFS makes this folder whenever it runs");
}

/// A placeholder under an older line is in nobody's way.
#[tokio::test]
async fn what_an_older_line_gave_away_blocks_nothing() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("Assets/.gitkeep", "");
    boat.write("Assets/.gitignore", "x\n");
    boat.commit("One");
    boat.write(".gitattributes", format!("Assets/**{TO_LFS}\n"));
    track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
    assert_eq!(read(&boat, ".gitattributes"), format!("Assets/**{TO_LFS}\n*.psd{TO_LFS}\n"));
    // A placeholder is an ordinary file for Git.
    let boat = harbour.init("b", &[]);
    boat.write("Assets/.gitkeep", "");
    boat.commit("One");
    let others = track(&harbour.open(&boat).await, &[Ignored::Folder(path("Assets"))], &[]).await.unwrap();
    assert_eq!(others, [path("Assets/.gitkeep")]);
}

/// Git writes where a link leads into the commit, past every filter.
#[tokio::test]
async fn a_link_is_not_given_to_git_lfs() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("bow.psd", "a picture\n");
    symlink("bow.psd", boat.root.join("link.psd")).unwrap();
    let wanted = [path("bow.psd"), path("link.psd")];
    for what in [psd().to_vec(), wanted.iter().cloned().map(Ignored::File).collect()] {
        let failure = track(&harbour.open(&boat).await, &what, &wanted).await.unwrap_err();
        assert!(failure.details.contains("link.psd is a link"), "{failure:?}");
        assert!(!exists(&boat.root.join(".gitattributes")) && is_without_lfs(&boat));
    }
}

/// The app was ended after the line was written and before the hooks were made.
#[tokio::test]
async fn what_was_cut_off_is_finished_by_the_same_command() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let line = format!("*.psd{TO_LFS}\n");
    boat.write(".gitattributes", &line);
    assert!(is_without_lfs(&boat));
    track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
    assert_eq!(read(&boat, ".gitattributes"), line);
    assert!(fs::read_to_string(boat.git_dir().join("hooks/pre-push")).unwrap().contains("git lfs pre-push"));
    assert_eq!(harbour.open(&boat).await.kept_in_lfs(&[path("bow.psd")]).await.unwrap(), [path("bow.psd")]);
}

/// They don't show up as changed, and the next commit does not take them along: each goes to Git LFS with its own next change.
#[tokio::test]
async fn files_that_are_committed_already_are_told_and_left_alone() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["sail.psd", "art/keel.psd", "a"] {
        write_long_ago(&boat, name, "old\n");
    }
    symlink("sail.psd", boat.root.join("link.psd")).unwrap();
    boat.commit("One");
    boat.write("bow.psd", "new\n");
    let others = track(&harbour.open(&boat).await, &psd(), &[path("bow.psd")]).await.unwrap();
    assert_eq!(others, [path("art/keel.psd"), path("sail.psd")]);

    let repository = harbour.open(&boat).await;
    let changed: Vec<_> = status(&repository).await.changes.into_iter().map(|change| change.path).collect();
    assert_eq!(changed, [path(".gitattributes"), path("bow.psd")]);
    commit(&repository, "Bow", &["bow.psd", ".gitattributes"]).await.unwrap();
    assert!(boat.git(&["cat-file", "blob", "HEAD:bow.psd"]).starts_with(NOTE));
    assert_eq!(boat.git(&["cat-file", "blob", "HEAD:sail.psd"]), "old");
    assert_eq!(status(&repository).await.changes, []);

    boat.write("sail.psd", "newer\n");
    commit(&repository, "Sail", &["sail.psd"]).await.unwrap();
    assert!(boat.git(&["cat-file", "blob", "HEAD:sail.psd"]).starts_with(NOTE));
    assert_eq!(boat.git(&["cat-file", "blob", "HEAD:art/keel.psd"]), "old");
    assert_eq!(status(&repository).await.changes, []);
    // What is given to Git LFS already is no news.
    assert_eq!(track(&repository, &psd(), &[]).await.unwrap(), []);
}

/// `git apply --cached` runs no filter, so chosen lines would stand in the commit as they are, and not as a note.
#[tokio::test]
async fn lines_that_were_chosen_before_are_not_committed_past_git_lfs() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("chart", "1\n2\n3\n4\n5\n6\n7\n8\n9\n");
    let first = boat.commit("One");
    boat.write("chart", "one\n2\n3\n4\n5\n6\n7\n8\nnine\n");
    let repository = harbour.open(&boat).await;
    let change = changes(&repository, &["chart"]).await.remove(0);
    let (diff, lines) = chosen(&repository, &change, &["1", "one"]).await;
    let mut half = request(&repository, "Half", &["chart"]).await;
    half.files[0].part = Part::Lines(vec![(diff, lines)]);
    track(&repository, &[Ignored::File(path("chart"))], &[]).await.unwrap();

    let repository = harbour.open(&boat).await;
    assert_eq!(kind(repository.commit(&half, &Control::default()).await), FailureKind::ChangedMeanwhile);
    assert_eq!(boat.id("HEAD"), first);
    let (diff, _) = chosen(&repository, &change, &[]).await;
    assert!(!diff.lines_can_be_chosen());
    commit(&repository, "Whole", &["chart", ".gitattributes"]).await.unwrap();
    assert!(boat.git(&["cat-file", "blob", "HEAD:chart"]).starts_with(NOTE));
}

/// The line of Git LFS stands in each of these, and none of them sends anything.
#[tokio::test]
async fn the_contents_go_up_whatever_the_users_own_hook_does_with_its_line() {
    let harbour = Harbour::new();
    let boat = fleet(&harbour).await;
    boat.write(".git/info/exclude", "ran\n");
    let call = "git lfs pre-push \"$@\"";
    let hooks = [
        format!("echo x >> ran\nwhile read -r line; do :; done\n{call}"),
        format!("echo x >> ran\nexit 0\n{call}"),
        format!("echo x >> ran\n{call} --dry-run"),
        format!("echo x >> ran\nif [ -n \"$NEVER_SET\" ]; then {call}; fi"),
    ];
    for (number, script) in (10..).zip(&hooks) {
        hook(&boat, "pre-push", script);
        let repository = harbour.open(&boat).await;
        boat.write("a b.film", film(number));
        commit(&repository, "Film", &["a b.film"]).await.unwrap();
        repository.push(&push(), &folders()).await.unwrap();
        assert!(contents(&harbour.path("server/lfs/objects")).contains(&film(number)), "{script}");
        assert_eq!(harbour.boat("server").id("main"), boat.id("main"));
    }
    assert_eq!(fs::read_to_string(boat.root.join("ran")).unwrap().lines().count(), hooks.len(), "the hooks ran too");

    // What can't be sent keeps the branch here, before the hook runs.
    let repository = harbour.open(&boat).await;
    boat.write("a b.film", film(20));
    commit(&repository, "Lost", &["a b.film"]).await.unwrap();
    for object in files_below(&boat.git_dir().join("lfs/objects")) {
        fs::remove_file(object).unwrap();
    }
    boat.write("a b.film", film(21));
    let there = harbour.boat("server").id("main");
    assert!(repository.push(&push(), &folders()).await.is_err());
    assert_eq!(harbour.boat("server").id("main"), there);
    assert_eq!(fs::read_to_string(boat.root.join("ran")).unwrap().lines().count(), hooks.len());
}
