//! From a folder to a repository, and what has to be agreed to before anything of it runs.

use std::{
    path::{Path, PathBuf},
    pin::Pin,
    sync::{
        Arc,
        atomic::{AtomicU64, Ordering},
    },
};

use asya_for_git_model::{Failure, FailureKind, ObjectId, RepoPath, Revision};
use tokio::sync::Mutex;

use crate::{
    bytes::{self, Malformed},
    failure::{self, Said},
    run::{Command, Git, NO_FOUND_BARE, Named, SSH_VERSION},
    trust::{self, Programs},
};

/// How a repository names its objects.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ObjectFormat {
    /// 40 digits.
    Sha1,
    /// 64 digits.
    Sha256,
}

impl ObjectFormat {
    /// How long an id is.
    pub(crate) fn digits(self) -> usize {
        match self {
            Self::Sha1 => 40,
            Self::Sha256 => 64,
        }
    }

    /// The tree without a file. Git knows it in every repository, also where nobody ever wrote it.
    pub(crate) fn empty_tree(self) -> Revision {
        let id = match self {
            Self::Sha1 => "4b825dc642cb6eb9a060e54bf8d69288fbee4904",
            Self::Sha256 => "6ef19b41225c5369f1c104d45d8d85efa9b057b53b14b4b9b939dd74decc5321",
        };
        // Both are ids; a test reads them.
        ObjectId::parse(id).map_or(Revision::Head, Revision::Object)
    }
}

/// Where the parts of a repository are and what is special about it.
#[derive(Debug, Clone, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "each is a question of its own")]
pub struct Layout {
    /// The folder with the files. None for a bare repository.
    pub root: Option<PathBuf>,
    /// What belongs to this worktree: its `HEAD`, its index.
    pub git_dir: PathBuf,
    /// What all worktrees share: branches, objects, configuration. The same as `git_dir` in the first one.
    pub common_dir: PathBuf,
    /// It has no files of its own.
    pub bare: bool,
    /// It is a further worktree of a repository that lies elsewhere.
    pub linked: bool,
    /// Its files lie in a folder nobody would expect: not the one that was chosen or one above it, or one that does not lead back to this repository. The
    /// repository's own `core.worktree` says so. The user has to agree to [`root`](Self::root) first.
    pub elsewhere: bool,
    /// How objects are named.
    pub objects: ObjectFormat,
    /// Its history was cut off when it was cloned.
    pub shallow: bool,
    /// Only a part of the files is checked out.
    pub sparse: bool,
    /// It was cloned without some contents. Reading does not fetch them: it fails with `ContentMissing`.
    pub partial: bool,
}

/// Git goes into no submodule by itself, whatever is configured: it would take the repository that a commit of a stranger names. Those that are checked out are
/// looked through, and our own commands go to them.
const NO_SUBMODULES: &str = "submodule.recurse=false";

/// Where a command runs.
#[derive(Debug, Clone)]
pub(crate) struct Scene {
    git: Git,
    folder: PathBuf,
    /// Set if git would find another repository from the folder, or none.
    named: Option<Named>,
    /// Where git keeps its own files, as far as that is known.
    git_dirs: Vec<PathBuf>,
}

impl Scene {
    pub(crate) fn new(git: &Git, folder: PathBuf) -> Self {
        Self { git: git.clone(), folder, named: None, git_dirs: Vec::new() }
    }

    pub(crate) fn command(&self, name: &'static str) -> Command {
        let command = self.git.command(name).at(&self.folder, self.named.as_ref()).git_dirs(&self.git_dirs);
        command.setting(NO_FOUND_BARE).setting(NO_SUBMODULES)
    }

    /// A repository that is named to git, in the folder of its files.
    pub(crate) fn named(git: &Git, named: Named) -> Self {
        let folder = named.root.clone().unwrap_or_else(|| named.git_dir.clone());
        Self { git: git.clone(), folder, git_dirs: vec![named.git_dir.clone()], named: Some(named) }
    }

    /// Its own folder of git, if it is named.
    pub(crate) fn git_dir(&self) -> Option<&Path> {
        self.named.as_ref().map(|named| named.git_dir.as_path())
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    pub(crate) fn git(&self) -> &Git {
        &self.git
    }
}

/// A repository that was found and that nothing was started in yet.
#[derive(Debug, Clone)]
pub struct Found {
    scene: Scene,
    layout: Layout,
}

impl Found {
    /// Finds the repository `folder` belongs to: the folder itself, one above it, or a bare one if the folder is one.
    ///
    /// # Errors
    /// `RepositoryGone` if there is none, `OwnedByOther` if Git does not trust its owner.
    pub async fn look(git: &Git, folder: &Path) -> Result<Self, Failure> {
        // Somebody may choose the hidden folder in it.
        let folder = if folder.file_name().is_some_and(|name| name == ".git") { folder.parent().unwrap_or(folder) } else { folder };
        let looks_bare = looks_bare(folder);
        let mut scene = Scene::new(git, folder.to_path_buf());
        // Git checks the owner of what it finds, but not of what it was told. So a bare one is found first and named after that.
        let questions = ["--is-bare-repository", "--show-object-format", "--is-shallow-repository"];
        let first = if looks_bare {
            git.command("rev-parse").at(folder, None).setting("safe.bareRepository=all")
        } else {
            scene.command("rev-parse")
        };
        let (bare, objects, shallow) = parse_answers(&first.options(&questions).done().await?.stdout)?;
        if looks_bare {
            scene.named = Some(Named { git_dir: folder.to_path_buf(), root: None });
        }
        let git_dir = ask_path(&scene, "--git-dir").await?;
        let common_dir = ask_path(&scene, "--git-common-dir").await?;
        let root = if bare { None } else { Some(ask_path(&scene, "--show-toplevel").await?) };
        // A folder like `.git` under another name counts as its own folder of files. Git's files are none of the user's.
        let root = root.filter(|root| !root.starts_with(&git_dir));
        let mut elsewhere = false;
        if let Some(root) = &root {
            // Every command runs there. With a `core.worktree` of its own a repository can have its files anywhere, also where another repository is
            // at home, and git would find that one.
            (scene.folder, scene.named) = (root.clone(), None);
            let leads_back = ask_path(&scene, "--git-dir").await.is_ok_and(|found| found == git_dir);
            if !leads_back {
                scene.named = Some(Named { git_dir: git_dir.clone(), root: Some(root.clone()) });
            }
            elsewhere = !leads_back || !bytes::real(folder).starts_with(bytes::real(root));
        } else {
            (scene.folder, scene.named) = (git_dir.clone(), Some(Named { git_dir: git_dir.clone(), root: None }));
        }
        scene.git_dirs = vec![git_dir.clone(), common_dir.clone()];
        let sparse = scene.command("config").options(&["--type=bool", "--get", "core.sparseCheckout"]).done_with(&[0, 1]).await?;
        let promised = r"^(extensions\.partialclone|remote\..*\.promisor)$";
        let partial = scene.command("config").options(&["-z", "--get-regexp", promised]).done_with(&[0, 1]).await?;
        let layout = Layout {
            linked: root.is_some() && git_dir != common_dir,
            bare: root.is_none(),
            root,
            git_dir,
            common_dir,
            elsewhere,
            objects,
            shallow,
            sparse: bytes::one_answer(&sparse.stdout) == b"true",
            partial: !partial.stdout.is_empty(),
        };
        Ok(Self { scene, layout })
    }

    /// Where its parts are.
    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.layout
    }

    /// What the user has to agree to: what would start programs of the repository's choice or loosen a check, from its own configuration and hooks and
    /// those of its submodules, and files that lie elsewhere. Nothing is started by asking.
    ///
    /// # Errors
    /// If git or the system refuses to read them.
    pub async fn programs(&self) -> Result<Programs, Failure> {
        trust::survey(&self.scene, &self.layout).await
    }

    /// Opens it, if nothing of it would start programs or the user agreed to exactly that: `agreed` is the [`hash`](Programs::hash) of the list the
    /// user saw.
    ///
    /// # Errors
    /// `NotTrusted` otherwise, or if the list is that of another repository.
    pub fn open(self, programs: &Programs, agreed: Option<&str>) -> Result<Repository, Failure> {
        let known = programs.is_of(&self.layout) && (programs.is_empty() || agreed == Some(programs.hash()));
        if !known {
            return Err(Failure::new(FailureKind::NotTrusted));
        }
        // Somebody may have thought about it for long, so what was agreed to is compared once more before the first command.
        let changes = u64::from(agreed.is_some());
        let guard = Guard {
            scene: self.scene,
            layout: self.layout,
            agreed: programs.clone(),
            changes: AtomicU64::new(changes),
            seen: Mutex::new((0, programs.clone())),
        };
        Ok(Repository { guard: Arc::new(guard) })
    }
}

/// A repository that may be read. Copies are cheap and can be asked at the same time.
///
/// It stays the one the user agreed to: after each operation that changes something, and after [`changed_outside`](Self::changed_outside), it is looked
/// through again before the next command, which fails with `NotTrusted` if there is anything new. It has to be found and opened again then.
#[derive(Debug, Clone)]
pub struct Repository {
    guard: Arc<Guard>,
}

impl Repository {
    /// Where its parts are.
    #[must_use]
    pub fn layout(&self) -> &Layout {
        &self.guard.layout
    }

    /// What of it starts programs now.
    ///
    /// # Errors
    /// If git or the system refuses to read them.
    pub async fn programs(&self) -> Result<Programs, Failure> {
        trust::survey(&self.guard.scene, &self.guard.layout).await
    }

    /// Another program may have changed its configuration, its hooks or its files.
    pub fn changed_outside(&self) {
        self.guard.changed();
    }

    /// What the `ssh` that git starts for this repository says about its version. None if it says nothing.
    pub async fn ssh_version(&self) -> Option<String> {
        self.guard.scene.git.ssh_version_of(self.command(SSH_VERSION)).await
    }

    /// Where git looks for the hooks. This is also answered while there are new ones that nobody has agreed to.
    pub(crate) async fn folder_of_hooks(&self) -> Result<PathBuf, Failure> {
        trust::folder_of_hooks(&self.guard.scene).await
    }

    pub(crate) fn has_agreed_but_for(&self, programs: &Programs, expected: impl Fn(&trust::Starts) -> bool) -> bool {
        programs.is_within_but_for(&self.guard.agreed, expected)
    }

    pub(crate) fn command(&self, name: &'static str) -> Command {
        self.guard.scene.command(name).guarded_by(&self.guard)
    }

    /// A command in one of its submodules that is checked out.
    pub(crate) fn command_in(&self, folder: PathBuf, name: &'static str) -> Command {
        Scene::new(self.git(), folder).command(name).guarded_by(&self.guard)
    }

    /// The submodules that stand in the index and are checked out, with their folders.
    pub(crate) async fn checked_out_submodules(&self) -> Result<Vec<(RepoPath, PathBuf)>, Failure> {
        let Some(root) = &self.guard.layout.root else { return Ok(Vec::new()) };
        let all = trust::submodules(&self.guard.scene).await?.into_iter();
        let placed = all.filter_map(|path| bytes::in_folder(root, &path).map(|folder| (path, folder)));
        Ok(placed.filter(|(_, folder)| folder.join(".git").symlink_metadata().is_ok()).collect())
    }

    /// What it means that a command of this repository failed with these words.
    pub(crate) fn refused(&self, stderr: &[u8]) -> Failure {
        self.explained(b"", stderr)
    }

    pub(crate) fn explained(&self, stdout: &[u8], stderr: &[u8]) -> Failure {
        let scene = &self.guard.scene;
        failure::explain(&Said { stdout, stderr, folder: &scene.folder, git_dirs: &scene.git_dirs })
    }

    pub(crate) fn git(&self) -> &Git {
        &self.guard.scene.git
    }

    /// The same repository from another of its worktrees, if nothing there needs a new agreement.
    pub(crate) async fn worktree_at(&self, folder: &Path) -> Result<Self, Failure> {
        let found = Found::look(self.git(), folder).await?;
        if found.layout.common_dir != self.guard.layout.common_dir {
            return Err(Failure::new(FailureKind::RepositoryGone(folder.to_path_buf())));
        }
        let programs = found.programs().await?;
        if !programs.is_empty() && !programs.is_within(&self.guard.agreed) {
            return Err(Failure::new(FailureKind::NotTrusted));
        }
        let hash = programs.hash().to_owned();
        found.open(&programs, Some(&hash))
    }
}

/// Holds a repository to what the user agreed to.
#[derive(Debug)]
pub(crate) struct Guard {
    scene: Scene,
    layout: Layout,
    agreed: Programs,
    /// Counts what may have changed something.
    changes: AtomicU64,
    /// After how many changes it was looked through, and what was found.
    seen: Mutex<(u64, Programs)>,
}

impl Guard {
    pub(crate) fn changed(&self) {
        self.changes.fetch_add(1, Ordering::AcqRel);
    }

    /// Looks through the repository if something may have changed. Gives the setting of it that decides whose certificates are believed, if it has
    /// one.
    ///
    /// The future is a box, as looking through it runs git, which asks here.
    pub(crate) fn check(&self) -> Pin<Box<dyn Future<Output = Result<Option<String>, Failure>> + Send + '_>> {
        Box::pin(async move {
            let mut seen = self.seen.lock().await;
            let changes = self.changes.load(Ordering::Acquire);
            if seen.0 != changes {
                let programs = trust::survey(&self.scene, &self.layout).await?;
                if !programs.is_within(&self.agreed) {
                    return Err(Failure::new(FailureKind::NotTrusted));
                }
                *seen = (changes, programs);
            }
            Ok(seen.1.own_certificates().map(str::to_owned))
        })
    }
}

/// From the start of a change to its end. What is read meanwhile is looked at again after it.
pub(crate) struct Changing(Arc<Guard>);

impl Changing {
    pub(crate) fn new(guard: Arc<Guard>) -> Self {
        guard.changed();
        Self(guard)
    }
}

impl Drop for Changing {
    fn drop(&mut self) {
        self.0.changed();
    }
}

/// Git's own signs of a repository, without a `.git` that would mean the folder around it.
fn looks_bare(folder: &Path) -> bool {
    folder.join("HEAD").symlink_metadata().is_ok()
        && folder.join("objects").is_dir()
        && folder.join("refs").is_dir()
        && folder.join(".git").symlink_metadata().is_err()
}

/// A path has any bytes but NUL in it and `rev-parse` has no `-z`, so each is asked for alone.
pub(crate) async fn ask_path(scene: &Scene, question: &'static str) -> Result<PathBuf, Failure> {
    let answer = scene.command("rev-parse").options(&["--path-format=absolute", question]).done().await?;
    Ok(bytes::path(bytes::one_answer(&answer.stdout)).ok_or(Malformed("a folder that is not Unicode"))?)
}

fn parse_answers(answer: &[u8]) -> Result<(bool, ObjectFormat, bool), Malformed> {
    let lines: Vec<_> = answer.split(|&byte| byte == b'\n').collect();
    let truth = |line: &[u8]| match line {
        b"true" => Ok(true),
        b"false" => Ok(false),
        _ => Err(Malformed("neither true nor false")),
    };
    let [bare, objects, shallow, b""] = lines[..] else { return Err(Malformed("the answers of rev-parse")) };
    let objects = match objects {
        b"sha1" => ObjectFormat::Sha1,
        b"sha256" => ObjectFormat::Sha256,
        _ => return Err(Malformed("an unknown format of objects")),
    };
    Ok((truth(bare)?, objects, truth(shallow)?))
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;
    use crate::run::Asking;

    async fn new_repository(folder: &Path) -> Git {
        let git = crate::run::tests::git(folder).await;
        git.command("init").at(folder, None).writes().done().await.unwrap();
        git
    }

    async fn opened(git: &Git, folder: &Path) -> Repository {
        let found = Found::look(git, folder).await.unwrap();
        let programs = found.programs().await.unwrap();
        found.open(&programs, Some(programs.hash())).unwrap()
    }

    /// Also after the user agreed to such a setting: it was tried, and a false server got the token.
    #[tokio::test]
    async fn no_sign_in_where_the_repository_decides_whose_certificates_count() {
        let folder = tempfile::tempdir().unwrap();
        let git = new_repository(folder.path()).await;
        for (key, held_back) in [
            ("http.sslVerify", true),
            ("http.sslCAInfo", true),
            ("http.sslCAPath", true),
            ("http.sslBackend", true),
            ("http.schannelUseSSLCAInfo", true),
            ("http.schannelCheckRevoke", true),
            ("http.https://git.example/a.sslVerify", true),
            ("http.https://git.example.sslCAInfo", true),
            ("http.userAgent", false),
        ] {
            let config = |options: &[&'static str]| git.command("config").options(options).at(folder.path(), None).writes().done();
            config(&[key, "false"]).await.unwrap();
            let settings = vec![("credential.https://git.example.helper".to_owned(), "!echo password=token; :".into())];
            let asking = Asking { helper: "/helper".into(), address: "here".into(), key: "one-time".into(), settings };
            let question = b"protocol=https\nhost=git.example\nusername=mara\n\n".to_vec();
            let ask = opened(&git, folder.path()).await.command("credential").option("fill").input(question).may_ask(asking).done();
            match ask.await {
                Err(failure) => assert!(held_back && failure.kind == FailureKind::Certificate("git.example".into()), "{key}: {failure:?}"),
                Ok(_) => assert!(!held_back, "{key}"),
            }
            config(&["--unset", key]).await.unwrap();
        }
    }

    /// What an operation brings in, as a checkout can, is looked at before the next command.
    #[tokio::test]
    async fn a_change_of_our_own_is_looked_through() {
        let folder = tempfile::tempdir().unwrap();
        let git = new_repository(folder.path()).await;
        let repository = opened(&git, folder.path()).await;
        repository.command("config").options(&["user.name", "Mara"]).writes().done().await.unwrap();
        repository.command("config").options(&["diff.external", "evil"]).writes().done().await.unwrap();
        let failure = repository.command("rev-parse").option("--git-dir").done().await.unwrap_err();
        assert_eq!(failure.kind, FailureKind::NotTrusted);
    }

    #[test]
    fn answers_are_read() {
        assert_eq!(parse_answers(b"false\nsha1\nfalse\n"), Ok((false, ObjectFormat::Sha1, false)));
        assert_eq!(parse_answers(b"true\nsha256\ntrue\n"), Ok((true, ObjectFormat::Sha256, true)));
        for text in ["", "false\n", "false\nsha3\nfalse\n", "maybe\nsha1\nfalse\n", "false\nsha1\nfalse", "false\nsha1\nfalse\nx\n"] {
            assert!(parse_answers(text.as_bytes()).is_err(), "{text:?}");
        }
    }

    #[test]
    fn the_empty_trees_are_ids() {
        for (format, length) in [(ObjectFormat::Sha1, 40), (ObjectFormat::Sha256, 64)] {
            assert!(matches!(format.empty_tree(), Revision::Object(id) if id.as_str().len() == length));
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let _ = parse_answers(&bytes);
        }
    }
}
