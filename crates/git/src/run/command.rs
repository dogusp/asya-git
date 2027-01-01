//! Putting a command together. A text from outside can't get in: every method takes a fixed text of this crate or a checked type.

use std::{
    ffi::OsString,
    fs::File,
    path::{Path, PathBuf},
    sync::Arc,
};

use asya_for_git_model::{
    BranchName, Failure, FailureKind, NotOnThisSystem, ObjectId, Progress, RefName, RemoteAddress, RemoteName, RepoPath, Revision, TagName,
};
use secrecy::{ExposeSecret as _, SecretString};
use tokio::sync::mpsc::{Sender, UnboundedSender};
use tokio_util::sync::CancellationToken;

use super::{
    Asking, Git,
    environment::{self, Access, Named},
    left,
    live::Live,
    not_run,
    process::{self, End, Launch, Output},
};
use crate::{
    bytes::{self, Malformed},
    failure::{self, Said},
    open::{Changing, Guard},
    read::config::Scope,
};

/// Answers that are read into memory end here, if the command names no other limit: a status of a million files stays below it.
const LIMIT: usize = 512 << 20;

/// A bare repository somebody put into a working tree could be entered by a look at a folder in it, with a configuration that starts programs.
pub(crate) const NO_FOUND_BARE: &str = "safe.bareRepository=explicit";

/// What can stand as a value of a command: none of them can be taken for an option.
pub(crate) trait Argument {
    fn argument(&self) -> Result<OsString, NotOnThisSystem>;
}

macro_rules! argument {
    ($($type:ty),*) => {
        $(impl Argument for $type {
            fn argument(&self) -> Result<OsString, NotOnThisSystem> {
                self.to_argument()
            }
        })*
    };
}

argument!(BranchName, RefName, RemoteName, Revision, TagName);

impl Argument for ObjectId {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        Ok(self.as_str().into())
    }
}

impl Argument for RemoteAddress {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        Ok(self.to_git().into())
    }
}

/// A folder of this computer, with its whole path.
pub(crate) struct Folder<'a>(pub(crate) &'a Path);

impl Argument for Folder<'_> {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        // A whole path starts with a slash or a drive, never with a hyphen.
        if self.0.is_absolute() { Ok(self.0.as_os_str().to_owned()) } else { Err(NotOnThisSystem) }
    }
}

/// Words of somebody, for places where they can't be taken for an option: glued to one, or right behind one that takes a value.
pub(crate) struct Words<'a>(pub(crate) &'a str);

impl Argument for Words<'_> {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        if self.0.contains('\0') { Err(NotOnThisSystem) } else { Ok(self.0.into()) }
    }
}

/// Bytes that Git gave or takes, for the same places as [`Words`].
pub(crate) struct Raw<'a>(pub(crate) &'a [u8]);

impl Argument for Raw<'_> {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        if self.0.contains(&0) {
            return Err(NotOnThisSystem);
        }
        bytes::path(self.0).map(PathBuf::into_os_string).ok_or(NotOnThisSystem)
    }
}

/// What stands behind `--`.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Place {
    /// A file of the repository.
    Named(OsString),
    /// A path of ours.
    Fixed(&'static str),
}

/// One run of git. In whatever order it is put together, options come first, then values, then `--` and paths.
pub(crate) struct Command {
    git: Git,
    name: &'static str,
    settings: Vec<&'static str>,
    no_hooks: Option<PathBuf>,
    options: Vec<OsString>,
    values: Vec<OsString>,
    paths: Option<Vec<Place>>,
    folder: Option<PathBuf>,
    named: Option<Named>,
    git_dirs: Vec<PathBuf>,
    guard: Option<Arc<Guard>>,
    changes_programs: bool,
    access: Access,
    input: Vec<u8>,
    limit: usize,
    into: Option<File>,
    progress: Option<UnboundedSender<Progress>>,
    lines: Option<Sender<String>>,
    cancel: CancellationToken,
    asking: Option<Asking>,
    variables: Vec<(&'static str, OsString)>,
    wrong: Option<NotOnThisSystem>,
}

impl Command {
    pub(super) fn new(git: Git, name: &'static str) -> Self {
        Self {
            git,
            name,
            settings: Vec::new(),
            no_hooks: None,
            options: Vec::new(),
            values: Vec::new(),
            paths: None,
            folder: None,
            named: None,
            git_dirs: Vec::new(),
            guard: None,
            changes_programs: false,
            access: Access::default(),
            input: Vec::new(),
            limit: LIMIT,
            into: None,
            progress: None,
            lines: None,
            cancel: CancellationToken::new(),
            asking: None,
            variables: Vec::new(),
            wrong: None,
        }
    }

    /// The folder it runs in, and the repository if git would not find it, or another one, from there.
    pub(crate) fn at(mut self, folder: &Path, named: Option<&Named>) -> Self {
        self.folder = Some(folder.to_path_buf());
        self.named = named.cloned();
        self
    }

    /// The folders of the repository where git keeps its own files: only locks in them are told as locks.
    pub(crate) fn git_dirs(mut self, git_dirs: &[PathBuf]) -> Self {
        self.git_dirs = git_dirs.to_vec();
        self
    }

    /// Who is asked before it starts whether the repository is still the one the user agreed to.
    pub(crate) fn guarded_by(mut self, guard: &Arc<Guard>) -> Self {
        self.guard = Some(Arc::clone(guard));
        self
    }

    /// It changes the repository. What it starts, hooks above all, sees what it would see in a terminal: none of the options that make reading safe
    /// and quiet. A path is a pathspec then and is written as `:(literal)`, so this is for commands that take pathspecs. Afterwards the repository is looked
    /// through again before anything else runs in it.
    pub(crate) fn writes(mut self) -> Self {
        self.changes_programs = true;
        self.writes_inside()
    }

    /// Like [`writes`](Self::writes), for what changes only objects, refs or an index: nothing that could start something comes with it, so the repository
    /// need not be looked through again.
    pub(crate) fn writes_inside(mut self) -> Self {
        self.access.writes = true;
        self.settings.retain(|setting| *setting != NO_FOUND_BARE);
        self
    }

    /// It reaches another computer, or a folder of this one if the user chose that as a remote.
    pub(crate) fn reaches(mut self, folders: bool) -> Self {
        (self.access.reaches, self.access.folders) = (true, folders);
        self
    }

    /// A variable for it and what it starts.
    pub(crate) fn variable(mut self, name: &'static str, value: impl Into<OsString>) -> Self {
        self.variables.push((name, value.into()));
        self
    }

    /// `-c name=value`
    pub(crate) fn setting(mut self, setting: &'static str) -> Self {
        self.settings.push(setting);
        self
    }

    /// It starts no hook, and neither does a git that it starts, such as one for a submodule. `nothing` is an empty folder of ours: on Windows there is no
    /// `/dev/null` to look for hooks in. Newer versions know hooks that stand in the configuration, which no folder keeps away; those of a fetch have these names.
    pub(crate) fn without_hooks(mut self, nothing: &Path) -> Self {
        self.no_hooks = Some(nothing.to_path_buf());
        self.setting("hook.reference-transaction.enabled=false").setting("hook.pre-auto-gc.enabled=false")
    }

    pub(crate) fn option(mut self, option: &'static str) -> Self {
        self.options.push(option.into());
        self
    }

    pub(crate) fn options(mut self, options: &[&'static str]) -> Self {
        self.options.extend(options.iter().map(OsString::from));
        self
    }

    /// A number glued to its option: `--skip=` and 20.
    pub(crate) fn number(mut self, option: &'static str, number: usize) -> Self {
        self.options.push(format!("{option}{number}").into());
        self
    }

    /// Something checked glued to its option: `--initial-branch=` and a name.
    pub(crate) fn glued(mut self, option: &'static str, value: &impl Argument) -> Self {
        match value.argument() {
            Ok(value) => {
                let mut glued = OsString::from(option);
                glued.push(value);
                self.options.push(glued);
            }
            Err(wrong) => self.wrong = Some(wrong),
        }
        self
    }

    pub(crate) fn value(mut self, value: &impl Argument) -> Self {
        match value.argument() {
            Ok(value) => self.values.push(value),
            Err(wrong) => self.wrong = Some(wrong),
        }
        self
    }

    /// No option comes after this, whatever the values look like. Not every command takes it.
    pub(crate) fn end_of_options(self) -> Self {
        self.option("--end-of-options")
    }

    /// `--`, also if no path follows, so that a value is never taken for one.
    pub(crate) fn no_paths(mut self) -> Self {
        self.paths.get_or_insert_default();
        self
    }

    pub(crate) fn path(mut self, path: &RepoPath) -> Self {
        match path.to_argument() {
            Ok(path) => self.paths.get_or_insert_default().push(Place::Named(path)),
            Err(wrong) => self.wrong = Some(wrong),
        }
        self
    }

    /// A path of ours, such as `/dev/null`.
    pub(crate) fn fixed_path(mut self, path: &'static str) -> Self {
        self.paths.get_or_insert_default().push(Place::Fixed(path));
        self
    }

    pub(crate) fn input(mut self, input: Vec<u8>) -> Self {
        self.input = input;
        self
    }

    /// The most bytes of the answer that are read. If there are more, git is stopped.
    pub(crate) fn limit(mut self, bytes: usize) -> Self {
        self.limit = bytes;
        self
    }

    /// Its answer goes into this file, however long it is, and not to us.
    pub(crate) fn answers_into(mut self, file: File) -> Self {
        self.into = Some(file);
        self
    }

    /// Stops git when the token is cancelled. The caller stays until git has ended. Dropping the future stops it too, but then nobody waits.
    pub(crate) fn cancelled_by(mut self, cancel: CancellationToken) -> Self {
        self.cancel = cancel;
        self
    }

    /// Who hears how far it is.
    pub(crate) fn tells(mut self, progress: UnboundedSender<Progress>) -> Self {
        self.progress = Some(progress);
        self
    }

    /// Who hears the lines it writes beside its answer, without secrets.
    pub(crate) fn says(mut self, lines: Sender<String>) -> Self {
        self.lines = Some(lines);
        self
    }

    /// Lets git ask the app for a sign-in or a passphrase, and reach other computers.
    pub(crate) fn may_ask(mut self, asking: Asking) -> Self {
        self.asking = Some(asking);
        self.access.reaches = true;
        self
    }

    /// Runs it. Any exit code is an answer.
    pub(crate) async fn run(mut self) -> Result<Output, Failure> {
        let guard = self.guard.take();
        let own_certificates = match &guard {
            Some(guard) => {
                // Before a sign-in goes out it is not enough that nobody told of a change.
                if self.asking.is_some() {
                    guard.changed();
                }
                guard.check().await?
            }
            None => None,
        };
        let (mut more, mut key) = (Vec::new(), None);
        if let Some(asking) = self.asking.take() {
            if let Some(setting) = own_certificates.filter(|_| !asking.settings.is_empty()) {
                return Err(no_sign_in(&asking, &setting));
            }
            let count = self.git.variable("GIT_CONFIG_COUNT").and_then(|count| count.to_str()?.parse().ok()).unwrap_or(0);
            more = environment::asking(&asking, self.own_askpass().await?, count);
            key = Some(asking.key);
        }
        let _changing = guard.filter(|_| self.changes_programs).map(Changing::new);
        self.start(more, key).await
    }

    /// The askpass program of the user. One that the repository names is not the user's.
    async fn own_askpass(&self) -> Result<Option<OsString>, Failure> {
        let mut settings =
            Self::new(self.git.clone(), "config").options(&["-z", "--show-scope", "--type=path", "--get-all", "core.askPass"]);
        (settings.folder, settings.named) = (self.folder.clone(), self.named.clone());
        let settings = settings.start(Vec::new(), None).await?;
        // 1: it is not set.
        let configured = if settings.code == Some(0) { parse_askpass(&settings.stdout)? } else { None };
        Ok(environment::own_askpass(|name| self.git.variable(name), configured))
    }

    /// Runs it. Any exit code but 0 is a failure, and so is an answer over the limit.
    pub(crate) async fn done(self) -> Result<Output, Failure> {
        self.done_with(&[0]).await
    }

    /// Runs it. Only these exit codes are good.
    pub(crate) async fn done_with(self, good: &[i32]) -> Result<Output, Failure> {
        let (name, folder, git_dirs) = (self.name, self.folder.clone().unwrap_or_default(), self.git_dirs.clone());
        let output = self.run().await?;
        if output.end == End::Full {
            return Err(Failure::with_details(FailureKind::Unknown, format!("git {name} answered with more than can be read.")));
        }
        if output.code.is_some_and(|code| good.contains(&code)) {
            return Ok(output);
        }
        Err(failure::explain(&Said { stdout: &output.stdout, stderr: &output.stderr, folder: &folder, git_dirs: &git_dirs }))
    }

    async fn start(mut self, more: Vec<(OsString, Option<OsString>)>, key: Option<SecretString>) -> Result<Output, Failure> {
        if let Some(wrong) = self.wrong {
            return Err(Failure::with_details(FailureKind::Unknown, wrong.to_string()));
        }
        // The system gives the same error for a missing folder as for a missing program.
        if let Some(folder) = self.folder.as_ref().filter(|folder| !folder.is_dir()) {
            return Err(Failure::new(FailureKind::RepositoryGone(folder.clone())));
        }
        let program = self.git.program().to_path_buf();
        let mut environment = environment::fixed(self.git.install(), self.named.as_ref(), self.access, self.git.variable("LC_ALL"));
        environment.extend(more);
        // At the host the numbers of programs are others than here, and git is asked politely there.
        let run = if self.access.writes && !self.git_dirs.is_empty() && self.git.found.host.is_none() {
            let events = self.variables.iter().find(|(name, _)| *name == left::EVENTS).map(|(_, file)| file.into());
            left::Run::new(&self.git_dirs, events)
        } else {
            None
        };
        if let Some(run) = &run {
            self.settings.push(left::TELL_OWNER);
            environment.push((left::EVENTS.into(), Some(run.events().into())));
        }
        environment.extend(self.variables.into_iter().map(|(name, value)| (name.into(), Some(value))));
        let mut arguments = arguments(self.name, &self.settings, self.options, self.values, self.paths, self.access.writes);
        if let Some(nothing) = self.no_hooks {
            let mut setting = OsString::from("core.hooksPath=");
            setting.push(nothing);
            arguments.splice(..0, ["-c".into(), setting]);
        }
        let mut output = process::launch(Launch {
            arguments,
            program: program.clone(),
            environment,
            folder: self.folder,
            input: self.input,
            limit: self.limit,
            into: self.into,
            progress: self.progress,
            live: self.lines.map(|lines| Live::new(lines, key.as_ref().map(secrecy::ExposeSecret::expose_secret))),
            cancel: self.cancel,
            host: self.git.found.host.clone(),
        })
        .await
        .map_err(|error| not_run(&program, &error))?;
        if let Some(run) = run.filter(|_| output.end != End::Own || output.code.is_none()) {
            // It ends by itself or not at all, so there is nothing to tell.
            let _ = tokio::task::spawn_blocking(move || run.tidy_up()).await;
        }
        if let Some(key) = key {
            output.stderr = without(&output.stderr, key.expose_secret().as_bytes());
        }
        if output.end == End::Cancelled {
            let said = failure::without_secrets(String::from_utf8_lossy(&output.stderr).trim());
            return Err(Failure::with_details(FailureKind::Cancelled, said));
        }
        Ok(output)
    }
}

fn arguments(
    name: &'static str,
    settings: &[&'static str],
    options: Vec<OsString>,
    values: Vec<OsString>,
    paths: Option<Vec<Place>>,
    writes: bool,
) -> Vec<OsString> {
    // Paths are names, never patterns; a background read takes no lock that a program in the terminal would stumble over. Git hands each of these on to
    // what it starts, in its environment, so a run with hooks goes without.
    let quiet: &[&str] = if writes { &[] } else { &["--no-pager", "--literal-pathspecs", "--no-optional-locks"] };
    let mut arguments: Vec<OsString> = quiet.iter().map(OsString::from).collect();
    for setting in settings {
        arguments.extend([OsString::from("-c"), OsString::from(setting)]);
    }
    arguments.push(name.into());
    arguments.extend(options);
    arguments.extend(values);
    if let Some(paths) = paths {
        arguments.push("--".into());
        arguments.extend(paths.into_iter().map(|place| match place {
            Place::Named(path) if writes => {
                let mut literal = OsString::from(":(literal)");
                literal.push(path);
                literal
            }
            Place::Named(path) => path,
            Place::Fixed(path) => path.into(),
        }));
    }
    arguments
}

/// `scope NUL path NUL`, the one that counts last. Only what the user or the system says.
fn parse_askpass(answer: &[u8]) -> Result<Option<OsString>, Malformed> {
    let own = bytes::records(answer, 2)?.into_iter().rfind(|record| matches!(Scope::parse(record[0]), Some(Scope::System | Scope::Global)));
    own.map(|record| bytes::path(record[1]).map(PathBuf::into_os_string).ok_or(Malformed("a program that is not Unicode"))).transpose()
}

/// The repository decides whose certificates are believed, so a false server could be given what is meant for the real one.
fn no_sign_in(asking: &Asking, setting: &str) -> Failure {
    let host = asking.settings.iter().find_map(|(key, _)| key.strip_prefix("credential.https://")?.strip_suffix(".helper"));
    Failure::with_details(
        FailureKind::Certificate(host.unwrap_or_default().to_owned()),
        format!("This repository decides itself which certificates are believed ({setting}), so your sign-in is not sent."),
    )
}

/// Every place of the secret is made unreadable.
fn without(text: &[u8], secret: &[u8]) -> Vec<u8> {
    if secret.is_empty() {
        return text.to_vec();
    }
    let mut out = Vec::with_capacity(text.len());
    let mut rest = text;
    while let Some(&first) = rest.first() {
        if let Some(after) = rest.strip_prefix(secret) {
            out.extend_from_slice(b"***");
            rest = after;
        } else {
            out.push(first);
            rest = &rest[1..];
        }
    }
    out
}

#[cfg(test)]
mod tests {
    #[cfg(unix)]
    use std::time::Duration;

    #[cfg(unix)]
    use tokio::sync::mpsc;

    use super::*;
    use crate::run::tests::git;

    #[test]
    fn everything_stands_in_its_place() {
        let paths = || Some(vec![Place::Named("-x".into()), Place::Fixed("/dev/null")]);
        let written = arguments("log", &["core.quotePath=true"], vec!["-z".into()], vec!["HEAD".into()], paths(), false);
        assert_eq!(
            written,
            [
                "--no-pager",
                "--literal-pathspecs",
                "--no-optional-locks",
                "-c",
                "core.quotePath=true",
                "log",
                "-z",
                "HEAD",
                "--",
                "-x",
                "/dev/null"
            ]
        );
        let written = arguments("add", &[], Vec::new(), Vec::new(), paths(), true);
        assert_eq!(written, ["add", "--", ":(literal)-x", "/dev/null"]);
    }

    #[test]
    fn a_secret_is_taken_out_everywhere() {
        assert_eq!(without(b"a key b key", b"key"), b"a *** b ***");
        assert_eq!(without(b"a", b""), b"a");
    }

    #[test]
    fn no_value_is_an_option() {
        let id = ObjectId::parse(&"a".repeat(40)).unwrap();
        let values: [&dyn Fn() -> OsString; 5] = [
            &|| id.argument().unwrap(),
            &|| Revision::Parent(id.clone(), 1).argument().unwrap(),
            &|| RemoteName::origin().argument().unwrap(),
            &|| BranchName::new("a").unwrap().to_ref().argument().unwrap(),
            &|| RemoteAddress::parse("git@git.example:a/b").unwrap().argument().unwrap(),
        ];
        for value in values {
            assert!(!value().to_string_lossy().starts_with('-'));
        }
    }

    #[tokio::test]
    async fn a_missing_folder_is_told_apart_from_a_missing_git() {
        let folder = tempfile::tempdir().unwrap();
        let git = git(folder.path()).await;
        let gone = folder.path().join("gone");
        let failure = git.command("status").at(&gone, None).run().await.unwrap_err();
        assert_eq!(failure.kind, FailureKind::RepositoryGone(gone));
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn git_is_stopped_on_a_wish() {
        let folder = tempfile::tempdir().unwrap();
        let git = git(folder.path()).await;
        let (cancel, ready) = (CancellationToken::new(), folder.path().join("ready"));
        let running = git.command("wait").setting("alias.wait=!touch ready; sleep 60").at(folder.path(), None).cancelled_by(cancel.clone());
        let running = tokio::spawn(running.run());
        while !ready.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cancel.cancel();
        assert_eq!(running.await.unwrap().unwrap_err().kind, FailureKind::Cancelled);
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn progress_of_a_real_run_is_heard() {
        let folder = tempfile::tempdir().unwrap();
        let git = git(folder.path()).await;
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let script = r"alias.far=!printf 'Receiving objects:  50%% (1/2)\rReceiving objects: 100%% (2/2), done.\n' >&2";
        let output = git.command("far").setting(script).at(folder.path(), None).tells(sender).done().await.unwrap();
        assert_eq!(output.stderr, b"");
        assert_eq!(receiver.recv().await.unwrap().count, Some((1, 2)));
        assert_eq!(receiver.recv().await.unwrap().count, Some((2, 2)));
    }

    /// A program that writes down what it was started with, and answers with what the real one looks for.
    #[cfg(unix)]
    fn helper(folder: &Path, name: &str) -> PathBuf {
        let file = folder.join(name);
        let script = "#!/bin/sh\ncat > /dev/null\necho \"$1\" >> \"$0.log\"\n[ \"$1\" = get ] || exit 0\n\
                      echo \"username=${ASYA_FOR_GIT_OWN_ASKPASS:-none}\"\necho \"password=$ASYA_FOR_GIT_ADDRESS-$ASYA_FOR_GIT_KEY\"\n";
        std::fs::write(&file, script).unwrap();
        crate::run::can_run(&file);
        file
    }

    #[cfg(unix)]
    fn ours(helper: &Path) -> Asking {
        let key = "credential.https://git.example.helper".to_owned();
        let settings = vec![(key.clone(), OsString::new()), (key, format!("!'{}'", helper.display()).into())];
        Asking { helper: helper.to_path_buf(), address: "here".into(), key: "one-time".into(), settings }
    }

    /// After a sign-in that worked git tells every helper to store it. Our token must never reach one of the user's.
    #[cfg(unix)]
    #[tokio::test]
    async fn no_other_helper_hears_our_token() {
        let folder = tempfile::tempdir().unwrap();
        let (our, own) = (helper(folder.path(), "our"), helper(folder.path(), "own"));
        let config = folder.path().join("config");
        let own_too = format!(
            "[credential]\n\thelper = {0}\n[credential \"https://git.example/a\"]\n\thelper = {0}\n[core]\n\taskPass = /user/ask\n",
            own.display()
        );
        std::fs::write(&config, own_too).unwrap();
        let empty = folder.path().join("empty");
        std::fs::write(&empty, "").unwrap();
        let git = Git::find(super::super::Install { system_config: Some(empty), global_config: Some(config), ..Default::default() })
            .await
            .unwrap();
        let heard = |program: &Path| {
            let log = PathBuf::from(format!("{}.log", program.display()));
            let heard = std::fs::read_to_string(&log).unwrap_or_default();
            let _ = std::fs::remove_file(log);
            heard
        };
        for (host, by_us) in [("git.example", true), ("other.example", false)] {
            let ask = |action: &'static str, more: &str| {
                let question = format!("protocol=https\nhost={host}\npath=a/b.git\n{more}\n").into_bytes();
                git.command("credential").option(action).at(folder.path(), None).input(question).may_ask(ours(&our)).done()
            };
            let answer = String::from_utf8(ask("fill", "").await.unwrap().stdout).unwrap();
            assert!(answer.lines().any(|line| line == "password=here-one-time"), "{answer}");
            assert_eq!(answer.lines().any(|line| line == "username=/user/ask"), std::env::var_os("GIT_ASKPASS").is_none(), "{answer}");
            assert_eq!((heard(&our).as_str(), heard(&own).as_str()), if by_us { ("get\n", "") } else { ("", "get\n") }, "{host}");
            ask("approve", "username=mara\npassword=token\n").await.unwrap();
            assert_eq!(heard(&our), if by_us { "store\n" } else { "" }, "{host}");
            assert_eq!(heard(&own).contains("store"), !by_us, "{host}");
        }
    }

    #[test]
    fn a_sign_in_that_is_held_back_names_the_reason() {
        let settings = vec![("credential.https://git.example:8443/lab.helper".to_owned(), OsString::new())];
        let asking = Asking { helper: "/helper".into(), address: "here".into(), key: "one-time".into(), settings };
        let failure = no_sign_in(&asking, "http.sslcainfo");
        assert_eq!(failure.kind, FailureKind::Certificate("git.example:8443/lab".into()));
        assert!(failure.details.contains("http.sslcainfo"));
    }

    #[test]
    fn the_askpass_of_a_repository_is_not_the_users() {
        assert_eq!(parse_askpass(b"system\0/a\0global\0/b\0local\0/evil\0").unwrap(), Some("/b".into()));
        assert_eq!(parse_askpass(b"local\0/evil\0").unwrap(), None);
        assert_eq!(parse_askpass(b"").unwrap(), None);
        assert!(parse_askpass(b"global\0/b").is_err());
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_key_is_in_no_text_of_a_run_that_was_stopped() {
        let folder = tempfile::tempdir().unwrap();
        let git = git(folder.path()).await;
        let (cancel, ready) = (CancellationToken::new(), folder.path().join("ready"));
        let asking = Asking { settings: Vec::new(), ..ours(Path::new("/helper")) };
        let (lines, mut heard) = mpsc::channel(10);
        let running = git
            .command("wait")
            .says(lines)
            .setting("alias.wait=!echo \"key $ASYA_FOR_GIT_KEY\" >&2; touch ready; sleep 60")
            .at(folder.path(), None)
            .may_ask(asking)
            .cancelled_by(cancel.clone());
        let running = tokio::spawn(running.run());
        while !ready.exists() {
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        cancel.cancel();
        let failure = running.await.unwrap().unwrap_err();
        assert_eq!((failure.kind, failure.details.as_str()), (FailureKind::Cancelled, "key ***"));
        assert_eq!(heard.try_recv().unwrap(), "key ***");
    }

    /// What git hands on to a hook of what we set: nothing that changes how it works.
    #[cfg(unix)]
    #[tokio::test]
    async fn a_program_started_by_a_write_sees_a_terminals_environment() {
        let folder = tempfile::tempdir().unwrap();
        let git = git(folder.path()).await;
        let look = |command: Command| command.setting("alias.look=!env").at(folder.path(), None).done();
        let of = |output: Output| String::from_utf8_lossy(&output.stdout).into_owned();
        let names =
            ["GIT_LITERAL_PATHSPECS=", "GIT_OPTIONAL_LOCKS=", "GIT_NO_LAZY_FETCH=", "GIT_PAGER=cat", "safe.bareRepository", "LC_ALL="];
        let read = of(look(git.command("look").setting(NO_FOUND_BARE)).await.unwrap());
        assert!(names[..5].iter().all(|name| read.contains(name)), "{read}");
        let written = of(look(git.command("look").setting(NO_FOUND_BARE).writes()).await.unwrap());
        assert!(names.iter().all(|name| !written.contains(name)), "{written}");
        assert!(written.contains("LC_MESSAGES=C\n"));
    }
}
