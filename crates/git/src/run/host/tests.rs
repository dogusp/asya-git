//! `stand_in.sh` stands in for `flatpak-spawn`. It follows its source: a group of its own, `SIGINT` to all of it, the variables of a session.

use std::{os::unix::ffi::OsStringExt as _, process, time::Instant};

use asya_for_git_model::{CommitText, FailureKind};
use proptest::prelude::*;
use tempfile::TempDir;
use tokio::time::sleep;

use super::*;
use crate::{
    Control, Found, NewRepository, Programs, Starts,
    run::{
        Asking, Git, Install,
        process::{End, launch},
    },
};

/// A computer outside of the sandbox.
struct Harbour {
    folder: TempDir,
    host: Host,
}

impl Harbour {
    fn new() -> Self {
        let folder = tempfile::tempdir().unwrap();
        let spawn = folder.path().join("flatpak-spawn");
        fs::write(&spawn, include_str!("stand_in.sh")).unwrap();
        crate::run::can_run(&spawn);
        let path = std::env::var("PATH").unwrap();
        fs::write(folder.path().join("session"), format!("export PATH='{path}' GIT_ASKPASS=/user/ask GIT_DIR=/elsewhere\n")).unwrap();
        fs::write(folder.path().join("config"), "[user]\n\tname = Mara\n\temail = mara@boats.example\n[gc]\n\tauto = 0\n").unwrap();
        let host = Host { spawn, info: folder.path().join("info"), silent: Arc::default() };
        Self { folder, host }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.folder.path().join(name)
    }

    fn read(&self, name: &str) -> String {
        fs::read_to_string(self.path(name)).unwrap_or_default()
    }

    fn install(&self) -> Install {
        Install { system_config: Some("/dev/null".into()), global_config: Some(self.path("config")), ..Install::default() }
    }

    async fn git(&self) -> Git {
        Git::find_at(Some(self.host.clone()), self.install()).await.unwrap()
    }

    /// A script that runs at the host, in the folder of this harbour.
    fn run(&self, script: &str) -> Launch {
        Launch {
            program: "/bin/sh".into(),
            arguments: vec!["-c".into(), script.into()],
            environment: Vec::new(),
            folder: Some(self.folder.path().to_path_buf()),
            input: Vec::new(),
            limit: 1 << 20,
            into: None,
            progress: None,
            live: None,
            cancel: CancellationToken::new(),
            host: Some(self.host.clone()),
        }
    }

    async fn until(&self, file: &str) {
        timeout(Duration::from_secs(20), async {
            while !self.path(file).exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    /// Whether somebody still makes this file again and again.
    async fn is_made(&self, file: &str) -> bool {
        sleep(Duration::from_millis(300)).await;
        let _ = fs::remove_file(self.path(file));
        sleep(Duration::from_millis(500)).await;
        self.path(file).exists()
    }
}

#[tokio::test]
async fn git_of_the_host_is_found_and_does_everything() {
    let harbour = Harbour::new();
    let git = harbour.git().await;
    assert!(git.program().is_absolute());
    let root = harbour.path("new");
    let new = NewRepository {
        folder: root.clone(),
        branch: None,
        files: vec![(asya_for_git_model::RepoPath::new("README.md").unwrap(), b"# new\n".to_vec())],
        commit: Some(CommitText { summary: "Begin".into(), ..CommitText::default() }),
    };
    assert_eq!(git.create_repository(&new, &Control::default()).await.unwrap().no_commit, None);
    let said = git.command("log").option("--format=%an: %s").at(&root, None).done().await.unwrap();
    assert_eq!(said.stdout, b"Mara: Begin\n");
    let asked = harbour.read("arguments");
    let folder = format!("--directory={}", root.display());
    for argument in ["--host", "--watch-bus", "--env-fd=8", "--forward-fd=9", "--unset-env=GIT_DIR", folder.as_str()] {
        assert!(asked.lines().any(|line| line == argument), "{argument}");
    }
}

#[tokio::test]
async fn the_key_stands_in_no_argument() {
    let harbour = Harbour::new();
    let git = harbour.git().await;
    let asking = Asking { helper: "/opt/helper".into(), address: "/run/asya".into(), key: "one-time".into(), settings: Vec::new() };
    git.command("version").at(harbour.folder.path(), None).may_ask(asking).done().await.unwrap();
    let variables = harbour.read("variables");
    // The askpass program is that of the session at the host, not that of the sandbox.
    for variable in ["ASYA_FOR_GIT_KEY=one-time", "ASYA_FOR_GIT_OWN_ASKPASS=/user/ask", "GIT_ASKPASS=/opt/helper", "GIT_TERMINAL_PROMPT=0"]
    {
        assert!(variables.lines().any(|line| line == variable), "{variable}: {variables}");
    }
    assert!(!harbour.read("arguments").contains("one-time"));
}

#[tokio::test]
async fn nothing_of_the_sandbox_reaches_the_host() {
    let harbour = Harbour::new();
    let odd = OsString::from_vec(b"/boats/\xff".to_vec());
    let mut wanted = harbour
        .run("printf '%s|%s|%s|' \"${CARGO_MANIFEST_DIR-none}\" \"${GIT_DIR-none}\" \"$LONG\" | wc -c; printf '%s' \"$ODD\"; cat; exit 3");
    // More than a pipe holds.
    let long = "x".repeat(300_000);
    wanted.environment = vec![
        ("LONG".into(), Some("first".into())),
        ("GIT_DIR".into(), None),
        ("LONG".into(), Some(long[..100_000].into())),
        ("ODD".into(), Some(odd)),
    ];
    wanted.input = b" and input".to_vec();
    let output = launch(wanted).await.unwrap();
    assert_eq!((output.code, output.end), (Some(3), End::Own));
    assert_eq!(output.stdout, [&b"100011\n/boats/\xff"[..], b" and input"].concat());
}

#[tokio::test]
async fn what_can_not_begin_is_told() {
    let harbour = Harbour::new();
    let named = |program: &str| Install { program: Some(program.into()), ..harbour.install() };
    for program in ["/nowhere/git", "git"] {
        let failure = Git::find_at(Some(harbour.host.clone()), named(program)).await.unwrap_err();
        assert_eq!(failure.kind, FailureKind::GitMissing, "{program}");
    }
    fs::write(harbour.path("refuses"), "").unwrap();
    let failure = Git::find_at(Some(harbour.host.clone()), harbour.install()).await.unwrap_err();
    assert_eq!(failure.kind, FailureKind::Unknown);
    assert!(format!("{failure:?}").contains("nobody is there"), "{failure:?}");
}

#[tokio::test]
async fn the_wish_to_stop_reaches_all_of_it() {
    let harbour = Harbour::new();
    fs::write(harbour.path("lock"), "").unwrap();
    // Its child does not listen.
    let script = "(trap '' INT; while :; do touch alive; sleep 0.05; done) &\ntrap 'rm lock; exit 1' INT; while :; do sleep 0.05; done";
    let cancel = CancellationToken::new();
    let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..harbour.run(script) }));
    harbour.until("alive").await;
    sleep(Duration::from_millis(200)).await;
    cancel.cancel();
    let output = running.await.unwrap().unwrap();
    assert_eq!((output.end, output.code), (End::Cancelled, Some(1)));
    assert!(!harbour.path("lock").exists());
    assert_eq!(harbour.read("signals"), "INT\n");
    assert!(!harbour.is_made("alive").await);
}

/// Another git that did a part of it goes a little later than the first.
#[tokio::test]
async fn what_git_started_has_time_to_tidy_up() {
    let harbour = Harbour::new();
    let script = "(trap 'sleep 0.3; rm lock; exit 1' INT; touch lock; while :; do sleep 0.05; done) &\ntrap 'exit 1' INT; while :; do sleep 0.05; done";
    let cancel = CancellationToken::new();
    let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..harbour.run(script) }));
    harbour.until("lock").await;
    cancel.cancel();
    let output = running.await.unwrap().unwrap();
    assert_eq!((output.end, output.code), (End::Cancelled, Some(1)));
    assert!(!harbour.path("lock").exists());
}

#[tokio::test]
async fn one_that_does_not_listen_is_ended_by_the_host() {
    let harbour = Harbour::new();
    let cancel = CancellationToken::new();
    let script = "trap '' INT; while :; do touch alive; sleep 0.05; done";
    let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..harbour.run(script) }));
    harbour.until("alive").await;
    cancel.cancel();
    let output = running.await.unwrap().unwrap();
    assert_eq!((output.end, output.code), (End::Cancelled, None));
    assert!(!harbour.is_made("alive").await);
}

/// `flatpak-spawn` is killed, or the bus goes: git goes on writing, and so nobody may go on.
#[tokio::test]
async fn a_lost_messenger_is_no_end() {
    let harbour = Harbour::new();
    let running = tokio::spawn(launch(harbour.run("touch begun; while [ ! -e enough ]; do sleep 0.05; done; echo done; exit 4")));
    harbour.until("begun").await;
    let killed = process::Command::new("kill").args(["-s", "KILL", harbour.read("spawn").trim()]).status().unwrap();
    assert!(killed.success());
    sleep(Duration::from_secs(1)).await;
    assert!(!running.is_finished());
    fs::write(harbour.path("enough"), "").unwrap();
    let output = running.await.unwrap().unwrap();
    assert_eq!((output.end, output.code), (End::Own, Some(4)));
    assert_eq!(output.stdout, b"done\n");
}

/// The same, and then somebody wants it to stop: the messenger can't be asked any more, the host can.
#[tokio::test]
async fn without_a_messenger_it_is_ended_by_the_host() {
    let harbour = Harbour::new();
    let cancel = CancellationToken::new();
    // Without the trap bash goes on if the signal comes just as one of these programs ends well.
    let script = "trap 'exit 1' INT; while :; do touch alive; sleep 0.05; done";
    let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..harbour.run(script) }));
    harbour.until("alive").await;
    assert!(process::Command::new("kill").args(["-s", "KILL", harbour.read("spawn").trim()]).status().unwrap().success());
    sleep(Duration::from_millis(300)).await;
    let start = Instant::now();
    cancel.cancel();
    assert_eq!(running.await.unwrap().unwrap().end, End::Cancelled);
    // It listens, so it goes at the first wish.
    assert!(start.elapsed() < PATIENCE);
    assert!(!harbour.is_made("alive").await);
}

#[tokio::test]
async fn a_word_that_does_not_arrive_is_said_again() {
    let harbour = Harbour::new();
    fs::write(harbour.path("fails-once"), "").unwrap();
    let cancel = CancellationToken::new();
    let script = "trap '' INT; while :; do touch alive; sleep 0.05; done";
    let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..harbour.run(script) }));
    harbour.until("alive").await;
    cancel.cancel();
    assert_eq!(running.await.unwrap().unwrap().end, End::Cancelled);
    assert!(!harbour.path("fails-once").exists());
    assert!(!harbour.is_made("alive").await);
}

#[tokio::test]
async fn one_that_begins_after_the_patience_is_ended_too() {
    let harbour = Harbour::new();
    fs::write(harbour.path("slow"), "").unwrap();
    let cancel = CancellationToken::new();
    let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..harbour.run("while :; do touch alive; sleep 0.05; done") }));
    harbour.until("spawn").await;
    sleep(Duration::from_millis(500)).await;
    cancel.cancel();
    assert_eq!(running.await.unwrap().unwrap().end, End::Cancelled);
    assert!(!harbour.is_made("alive").await);
    assert_eq!(harbour.host.silent(), 0);
}

#[tokio::test]
async fn a_run_that_nobody_reaches_is_told_until_it_ends() {
    let harbour = Harbour::new();
    let git = harbour.git().await;
    let running = tokio::spawn(launch(harbour.run("touch begun; while [ ! -e enough ]; do sleep 0.05; done")));
    harbour.until("begun").await;
    assert_eq!(git.unanswered(), 0);
    assert!(process::Command::new("kill").args(["-s", "KILL", harbour.read("spawn").trim()]).status().unwrap().success());
    timeout(Duration::from_secs(20), async {
        while git.unanswered() == 0 {
            sleep(Duration::from_millis(50)).await;
        }
    })
    .await
    .unwrap();
    assert!(!running.is_finished());
    fs::write(harbour.path("enough"), "").unwrap();
    assert_eq!(running.await.unwrap().unwrap().code, Some(0));
    assert_eq!(git.unanswered(), 0);
}

#[tokio::test]
async fn a_dropped_one_is_stopped() {
    let harbour = Harbour::new();
    let running = tokio::spawn(launch(harbour.run("trap 'touch ended; exit' INT; touch ready; while :; do sleep 0.05; done")));
    harbour.until("ready").await;
    running.abort();
    harbour.until("ended").await;
}

/// The sandbox has no folder `/outside`.
#[tokio::test]
async fn hooks_are_those_of_the_host() {
    let harbour = Harbour::new();
    let hooks = harbour.path("outside/hooks");
    fs::create_dir_all(&hooks).unwrap();
    let program = |name: &str, content: &str| {
        fs::write(hooks.join(name), content).unwrap();
        crate::run::can_run(&hooks.join(name));
    };
    program("pre-commit", "x");
    program("pre-rebase.sample", "x");
    fs::write(hooks.join("commit-msg"), "no program").unwrap();
    std::os::unix::fs::symlink("nowhere", hooks.join("pre-push")).unwrap();
    std::os::unix::fs::symlink("/bin/sh", hooks.join("post merge")).unwrap();
    let git = harbour.git().await;
    let root = harbour.path("a");
    fs::create_dir(&root).unwrap();
    git.command("init").at(&root, None).writes().done().await.unwrap();
    // By hand: the stand-in would write its own name of the folder.
    let config = root.join(".git/config");
    fs::write(&config, fs::read_to_string(&config).unwrap() + "[core]\n\thooksPath = /outside/hooks\n").unwrap();

    let found = Found::look(&git, &root).await.unwrap();
    let hooks_of = |programs: &Programs| {
        let list = programs.list().iter().map(|program| match &program.starts {
            Starts::Hook { file, content } => (file.to_str().unwrap().to_owned(), content.len()),
            other => panic!("{other:?}"),
        });
        list.collect::<Vec<_>>()
    };
    let programs = found.programs().await.unwrap();
    let wanted = [("/outside/hooks/post merge", 64), ("/outside/hooks/pre-commit", 64), ("/outside/hooks/pre-push", 0)];
    assert_eq!(hooks_of(&programs), wanted.map(|(name, length)| (name.to_owned(), length)));
    // What was agreed to is not what the link leads to now.
    program("nowhere", "y");
    let now = found.programs().await.unwrap();
    assert_ne!(now.hash(), programs.hash());
    assert_eq!(hooks_of(&now).len(), 4);
    // Nothing there is no hook, a link in the place of the folder is one.
    fs::remove_dir_all(&hooks).unwrap();
    assert!(found.programs().await.unwrap().is_empty());
    std::os::unix::fs::symlink("nowhere", &hooks).unwrap();
    assert_eq!(hooks_of(&found.programs().await.unwrap()), [("/outside/hooks".to_owned(), 0)]);
}

/// The same as `hooks_here` in `trust.rs` finds on this computer.
#[tokio::test]
async fn what_husky_starts_is_found_at_the_host_too() {
    let harbour = Harbour::new();
    for husky in ["outside/a b", "outside/other"] {
        fs::create_dir_all(harbour.path(husky).join("_")).unwrap();
        for (name, content) in [
            ("_/h", "between"),
            ("_/pre-push", "x"),
            ("_/commit-msg", "off"),
            ("_/.gitignore", "*"),
            ("pre-push", "own"),
            ("commit-msg", "own"),
        ] {
            fs::write(harbour.path(husky).join(name), content).unwrap();
        }
        crate::run::can_run(&harbour.path(husky).join("_/pre-push"));
    }
    fs::rename(harbour.path("outside/other/_"), harbour.path("outside/other/hooks")).unwrap();
    let names = async |folder: &str| {
        let mut found = harbour.host.hooks(Path::new(folder)).await.unwrap();
        found.sort();
        assert!(found.iter().all(|(_, hash)| hash.is_some()));
        found.into_iter().map(|(file, _)| file.to_str().unwrap().to_owned()).collect::<Vec<_>>()
    };
    // A shell reads these, so nothing says that they may run.
    assert_eq!(names("/outside/a b/_").await, ["/outside/a b/_/h", "/outside/a b/_/pre-push", "/outside/a b/pre-push"]);
    assert_eq!(names("/outside/other/hooks").await, ["/outside/other/hooks/pre-push"]);
    let before = harbour.host.hooks(Path::new("/outside/a b/_")).await.unwrap();
    fs::write(harbour.path("outside/a b/pre-push"), "another").unwrap();
    assert_ne!(harbour.host.hooks(Path::new("/outside/a b/_")).await.unwrap(), before);
}

#[tokio::test]
async fn a_folder_that_is_another_at_the_host_is_told() {
    let harbour = Harbour::new();
    fs::create_dir_all(harbour.path("outside/only-there")).unwrap();
    let (same, there) = (harbour.folder.path(), Path::new("/outside/only-there"));
    assert_eq!(harbour.host.differs(&[same, Path::new("/")]).await.unwrap(), None);
    assert_eq!(harbour.host.differs(&[same, there]).await.unwrap(), Some(there));
    let nowhere = Path::new("/nowhere/at all");
    assert_eq!(harbour.host.differs(&[nowhere]).await.unwrap(), Some(nowhere));
}

#[test]
fn hooks_are_read_by_their_bytes() {
    let hash = "0a".repeat(32);
    let read = parse_hooks(format!("a\nb\0{hash}\0broken\0\0\0\0../own\0{hash}\0").as_bytes()).unwrap();
    let own = (Some("../own".into()), Some(hash.clone()));
    assert_eq!(read, [(Some("a\nb".into()), Some(hash.clone())), (Some("broken".into()), None), (None, None), own]);
    assert_eq!(parse_hooks(b"").unwrap(), []);
    let names = ["../../a", "a/b", "/a", "..", "../", "../..", "../a/b"].map(|name| format!("{name}\0{hash}\0"));
    for wrong in ["a", "a\0", "a\0short\0"].into_iter().chain(names.iter().map(String::as_str)) {
        assert!(parse_hooks(wrong.as_bytes()).is_err(), "{wrong}");
    }
}

#[test]
fn the_helper_has_another_name_at_the_host() {
    let harbour = Harbour::new();
    let helper = Path::new("/app/bin/asya-for-git-helper");
    assert_eq!(harbour.host.name_of(helper), helper);
    for version in ["one", "two"] {
        let info =
            format!("[Application]\nname=a\napp-path=/wrong\n\n[Instance]\ninstance-id=7\napp-path=/srv/my\\sapps/{version}/files\n");
        fs::write(&harbour.host.info, info).unwrap();
        assert_eq!(harbour.host.name_of(helper), PathBuf::from(format!("/srv/my apps/{version}/files/bin/asya-for-git-helper")));
    }
    for other in ["/home/mara/helper", "/application/helper"] {
        assert_eq!(harbour.host.name_of(Path::new(other)), Path::new(other));
    }
}

#[test]
fn only_a_whole_path_is_taken() {
    for info in [
        "",
        "[Instance]\n",
        "[Instance]\napp-path=files\n",
        "[Instance]\napp-path=/a\\x\n",
        "[Other]\napp-path=/a\n",
        "[Instance]\napp-paths=/a\n",
    ] {
        assert_eq!(app_path(info.as_bytes()), None, "{info}");
    }
    assert_eq!(app_path(b"[Instance]\napp-path = /a\\\\b\n"), Some("/a\\b".into()));
}

#[test]
fn what_the_host_says_is_read_whole() {
    let look = parse_look(b"/usr/bin/git\0=/user/ask\0\0=\0=2\0").unwrap();
    assert_eq!(look.git, Some("/usr/bin/git".into()));
    assert_eq!(look.session, [("GIT_ASKPASS", "/user/ask".into()), ("LC_ALL", "".into()), ("GIT_CONFIG_COUNT", "2".into())]);
    for nothing in [&b"\0\0\0\0\0"[..], b"./git\0\0\0\0\0", b"alias git\0\0\0\0\0"] {
        assert_eq!(parse_look(nothing).unwrap().git, None);
    }
    for wrong in [&b""[..], b"/usr/bin/git", b"/usr/bin/git\0", b"/usr/bin/git\0a\0\0\0\0", b"/usr/bin/git\0\0\0\0\0\0"] {
        assert!(parse_look(wrong).is_err());
    }
}

#[test]
fn a_variable_takes_the_way_that_carries_it() {
    let odd = OsString::from_vec(b"/\xff".to_vec());
    let set = |name: &str, value: &str| (OsString::from(name), Some(OsString::from(value)));
    let environment = [set("A", "1"), ("B".into(), None), set("A", "2=3"), set("C", ""), ("D".into(), Some(odd.clone()))];
    let mut named = OsString::from("D=");
    named.push(odd);
    let wanted = Variables { handed: b"A=2=3\0C=\0".to_vec(), named: vec![named], taken_out: vec!["B".into()] };
    assert_eq!(Variables::of(&environment).unwrap(), wanted);
    assert_eq!(Variables::of(&[set("A", "1\0B=2")]).unwrap_err().kind(), io::ErrorKind::InvalidInput);
}

proptest! {
    #[test]
    fn no_answer_breaks_the_readers(bytes in proptest::collection::vec(prop_oneof![Just(0), Just(b'='), Just(b'\\'), Just(b'\n'), any::<u8>()], 0..80)) {
        if let Ok(look) = parse_look(&bytes) {
            prop_assert!(look.git.is_none_or(|git| git.is_absolute()));
        }
        let _ = parse_hooks(&bytes);
        prop_assert!(app_path(&[&b"[Instance]\napp-path="[..], &bytes].concat()).is_none_or(|path| path.is_absolute()));
    }

    #[test]
    fn what_was_set_comes_back(git in "/[a-z/]{0,20}", ask in proptest::option::of("[^\0]{0,20}")) {
        let said = ask.as_ref().map_or_else(String::new, |ask| format!("={ask}"));
        let look = parse_look(format!("{git}\0{said}\0\0\0\0").as_bytes()).unwrap();
        prop_assert_eq!(look.git, Some(PathBuf::from(git)));
        prop_assert_eq!(look.session.first().map(|(_, value)| value.to_str().unwrap().to_owned()), ask);
    }
}
