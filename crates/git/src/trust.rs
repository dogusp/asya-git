//! What a stranger's repository would do beyond keeping files: programs named in its own configuration, its hooks, the commands of a rebase that waits in it,
//! settings that loosen a check, and a folder of files that is not its own.
//!
//! A clone brings none of them, a folder that was copied or unpacked may. They are found with `git config --list` and `git ls-files --stage`, which
//! start nothing, before any command that could. Submodules count too: `git status` looks into each with that one's own configuration. So do those that
//! only lie in `.git/modules`: neither the index nor a folder has to name one of them, and as soon as a commit from the remote does, git uses it as it is.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsStr,
    fs::{self, File},
    io::{self, Read as _},
    path::{Component, Path, PathBuf},
};

use asya_for_git_model::{Failure, FailureKind, RepoPath};
use sha2::{Digest as _, Sha256};

use crate::{
    bytes,
    failure::{of_system, without_secrets},
    open::{Layout, Scene, ask_path},
    read::config::{self, Entry, Scope},
    run::{Git, Named, is_program},
};

/// More submodules than this are not looked into; such a repository can't be opened.
const SUBMODULES_MAX: usize = 5_000;
/// More folders than this below `.git/modules` are not looked through; such a repository can't be opened.
const MODULE_FOLDERS_MAX: usize = 1_000_000;
/// Settings and `ls-files` of very large repositories stay below this.
const ANSWER_MAX: usize = 1 << 30;
/// A rebase of a hundred thousand commits stays below this. A longer list is not read half: the repository can't be opened.
const TODO_MAX: u64 = 32 << 20;

/// What the user has to agree to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub enum Starts {
    /// A setting whose value is a program, or that brings in more settings.
    Setting {
        /// Its name, such as `core.fsmonitor`.
        key: String,
        /// The program, without passwords.
        value: String,
        /// The files of the repository it names. Another content of them is another program.
        scripts: Vec<PathBuf>,
    },
    /// A setting that decides which way a connection takes, or who is believed: certificates, proxies, keys.
    Loosens {
        /// Its name, such as `http.sslverify`.
        key: String,
        /// Its value, without passwords.
        value: String,
    },
    /// A hook.
    Hook {
        /// The file.
        file: PathBuf,
        /// The SHA-256 of its content, so that another content is another hook. Empty for a link that leads to nothing: it starts whatever is there one day.
        content: String,
    },
    /// A command in the list of a rebase that waits. Going on with it starts the command.
    Rebase {
        /// The command.
        command: String,
        /// The files of the repository it names.
        scripts: Vec<PathBuf>,
    },
    /// A push to one address goes to others as well.
    Sends {
        /// The remote.
        remote: String,
        /// All its addresses, without passwords.
        addresses: Vec<String>,
    },
    /// The files of the repository lie in a folder nobody would expect ([`Layout::elsewhere`]): it would show and change that one.
    Files {
        /// The folder.
        root: PathBuf,
    },
}

/// Something the user has to agree to.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
pub struct Program {
    /// The submodule it stands in; none for the repository itself. One that is not checked out has the name of its folder in `.git/modules`.
    pub submodule: Option<RepoPath>,
    /// What it is.
    pub starts: Starts,
}

/// One of them, with what is not shown but counts: the bytes of a value, the contents of scripts.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Piece {
    program: Program,
    exact: Vec<Vec<u8>>,
}

/// All that a repository would start, at one moment.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Programs {
    list: Vec<Program>,
    /// In order.
    pieces: Vec<Piece>,
    hash: String,
    git_dir: PathBuf,
}

impl Programs {
    fn new(mut pieces: Vec<Piece>, layout: &Layout) -> Self {
        pieces.sort();
        pieces.dedup();
        let list = pieces.iter().map(|piece| piece.program.clone()).collect();
        Self { list, hash: hash(&pieces), pieces, git_dir: layout.git_dir.clone() }
    }

    /// Each of them, always in the same order.
    #[must_use]
    pub fn list(&self) -> &[Program] {
        &self.list
    }

    /// Whether there is nothing to agree to.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }

    /// Stands for exactly this list, contents of hooks and scripts included: what is kept when the user agrees.
    #[must_use]
    pub fn hash(&self) -> &str {
        &self.hash
    }

    pub(crate) fn is_of(&self, layout: &Layout) -> bool {
        self.git_dir == layout.git_dir
    }

    /// Whether all of it stands in what was agreed to. A rebase that goes on has fewer commands than before, and nobody has to be asked about that.
    pub(crate) fn is_within(&self, agreed: &Self) -> bool {
        self.pieces.iter().all(|piece| agreed.pieces.binary_search(piece).is_ok())
    }

    /// The same, where what is `expected` may be new.
    pub(crate) fn is_within_but_for(&self, agreed: &Self, expected: impl Fn(&Starts) -> bool) -> bool {
        self.pieces.iter().all(|piece| {
            agreed.pieces.binary_search(piece).is_ok() || (piece.program.submodule.is_none() && expected(&piece.program.starts))
        })
    }

    /// A setting in it that decides whose certificates are believed. With one, and a proxy or an address for a name beside it, a repository can put any
    /// server in the place of the real one, so no sign-in is sent then, whatever the user agreed to.
    pub(crate) fn own_certificates(&self) -> Option<&str> {
        self.list.iter().find_map(|program| match &program.starts {
            Starts::Loosens { key, .. } if decides_certificates(key) => Some(key.as_str()),
            _ => None,
        })
    }
}

fn hash(pieces: &[Piece]) -> String {
    let mut hasher = Sha256::new();
    // Each part with its length, so that no two lists give the same bytes.
    let mut add = |bytes: &[u8]| {
        hasher.update(u64::try_from(bytes.len()).unwrap_or(u64::MAX).to_le_bytes());
        hasher.update(bytes);
    };
    for Piece { program, exact } in pieces {
        add(program.submodule.as_ref().map_or(&b""[..], RepoPath::as_bytes));
        let (kind, name): (&[u8], &[u8]) = match &program.starts {
            Starts::Setting { key, .. } => (&b"setting"[..], key.as_bytes()),
            Starts::Loosens { key, .. } => (&b"loosens"[..], key.as_bytes()),
            Starts::Hook { file, .. } => (&b"hook"[..], bytes::of(file.as_os_str())),
            Starts::Rebase { .. } => (&b"rebase"[..], &b""[..]),
            Starts::Sends { remote, .. } => (&b"sends"[..], remote.as_bytes()),
            Starts::Files { root } => (&b"files"[..], bytes::of(root.as_os_str())),
        };
        add(kind);
        add(name);
        add(&exact.len().to_le_bytes());
        for part in exact {
            add(part);
        }
    }
    bytes::hex(&hasher.finalize())
}

/// A command with the setting it stands in, none for one of a rebase that waits.
type Started = (Option<String>, Vec<u8>);

/// One that is looked through.
struct Looked {
    scene: Scene,
    submodule: Option<RepoPath>,
    /// It was found where git keeps submodules, and no folder of files leads to it.
    is_kept: bool,
}

/// Looks through the repository and its submodules, and theirs.
pub(crate) async fn survey(scene: &Scene, layout: &Layout) -> Result<Programs, Failure> {
    let mut pieces = Vec::new();
    let mut waiting = vec![Looked { scene: scene.clone(), submodule: None, is_kept: false }];
    // The own folders of git, with every link on them followed: those that were looked through, and those where git keeps submodules of them.
    let (mut known, mut modules) = (BTreeSet::new(), Vec::new());
    // Where the files of a submodule may lie. Of a further worktree, those of the main one too.
    let homes: Vec<_> =
        layout.root.iter().map(PathBuf::as_path).chain(layout.common_dir.parent().filter(|_| layout.linked)).map(bytes::real).collect();
    let own_folders = own_folders(scene, layout).await?;
    let mut seen = 0;
    loop {
        let Some(Looked { scene, submodule, is_kept }) = waiting.pop() else {
            // Those that a folder of files leads to come first, as they have a name that the user knows.
            let within = scene.git().host().map(|_| own_folders.clone());
            let found = kept_modules(std::mem::take(&mut modules), within).await?;
            waiting.extend(found.into_iter().filter(|(git_dir, _)| !known.contains(git_dir)).map(|(git_dir, name)| {
                let named = Named { git_dir: git_dir.clone(), root: Some(git_dir.clone()) };
                Looked { scene: Scene::named(scene.git(), named), submodule: Some(name), is_kept: true }
            }));
            seen += waiting.len();
            if seen > SUBMODULES_MAX {
                return Err(too_many());
            }
            if waiting.is_empty() {
                break;
            }
            continue;
        };
        let dirs = if submodule.is_none() { Some((layout.git_dir.clone(), layout.common_dir.clone())) } else { dirs_of(&scene).await? };
        let Some((git_dir, common_dir)) = dirs else { continue };
        if !known.insert(bytes::real(&git_dir)) {
            continue;
        }
        modules.extend([git_dir.join("modules"), common_dir.join("modules")]);
        let is_bare = is_kept || (submodule.is_none() && layout.bare);
        let mut found = Vec::new();
        if submodule.is_none() && layout.elsewhere {
            found.extend(layout.root.clone().map(files));
        }
        let settings = settings(&scene).await?;
        if !is_bare && settings.iter().any(|entry| is_own(entry.scope) && entry.key == "core.worktree") {
            let root = ask_path(&scene, "--show-toplevel").await?;
            if bytes::real(&root) != bytes::real(scene.folder()) {
                found.push(files(root));
            }
        }
        // Where a submodule is kept, if not below `modules` (`extensions.submodulePathConfig`).
        modules.extend(places_of_submodules(&settings).flat_map(|place| [scene.folder().join(&place), git_dir.join(&place)]));
        found.extend(sends(&settings));
        // Where the files a command names can lie, and what waits: only the repository itself is ever told to go on.
        let mut folders = vec![scene.folder().to_path_buf()];
        let mut commands = Vec::new();
        if submodule.is_none() {
            folders.extend([layout.git_dir.clone(), layout.common_dir.clone()]);
            commands = waiting_commands(layout.git_dir.clone()).await?;
        }
        if is_kept {
            let (root, hooks) = of_kept(&settings, &git_dir);
            found.extend(root.clone().filter(|root| !homes.iter().any(|home| root.starts_with(home))).map(files));
            folders.extend(root);
            commands.extend(hooks);
        }
        for entry in settings.iter().filter(|entry| is_own(entry.scope)) {
            match meaning(&entry.key, &entry.value) {
                Some(Meaning::Starts) => commands.push((Some(entry.key.clone()), entry.value.clone())),
                Some(Meaning::Loosens) => found.push(loosened(entry)),
                None => {}
            }
        }
        found.extend(with_scripts(commands, folders).await?);
        if hooks_are_own(&settings) {
            let folder = scene.command("rev-parse").options(&["--path-format=absolute", "--git-path", "hooks"]).done().await?;
            let folder = bytes::path(bytes::one_answer(&folder.stdout)).ok_or(bytes::Malformed("a folder that is not Unicode"))?;
            found.extend(hooks(scene.git(), folder).await?);
        }
        pieces.extend(found.into_iter().map(|mut piece| {
            piece.program.submodule.clone_from(&submodule);
            piece
        }));
        if is_bare {
            continue;
        }
        for path in submodules(&scene).await? {
            let Some(folder) = bytes::in_folder(scene.folder(), &path) else { continue };
            // One that was never fetched has nothing, and a look there would find the repository around it.
            if folder.join(".git").symlink_metadata().is_err() {
                continue;
            }
            seen += 1;
            if seen > SUBMODULES_MAX {
                return Err(too_many());
            }
            let whole = match &submodule {
                Some(outer) => RepoPath::new([outer.as_bytes(), b"/", path.as_bytes()].concat()).unwrap_or(path),
                None => path,
            };
            waiting.push(Looked { scene: Scene::new(scene.git(), folder), submodule: Some(whole), is_kept: false });
        }
    }
    Ok(Programs::new(pieces, layout))
}

/// The folders of the repository itself, with every link on them followed.
async fn own_folders(scene: &Scene, layout: &Layout) -> Result<Vec<PathBuf>, Failure> {
    let folders = [scene.folder(), &layout.git_dir, &layout.common_dir];
    if let Some(host) = scene.git().host() {
        // Lists and scripts in these folders are read here and started there. Where a sandbox has another folder under the name, or none, nobody could say what runs.
        if let Some(other) = host.differs(&folders).await.map_err(|error| of_system(scene.folder(), &error))? {
            return Err(Failure::new(FailureKind::AccessDenied(other.to_path_buf())));
        }
    }
    Ok(folders.map(bytes::real).to_vec())
}

/// Where git keeps its own files of a submodule. None if it only looks like a repository, as what an interrupted clone left, and git won't use it either.
async fn dirs_of(scene: &Scene) -> Result<Option<(PathBuf, PathBuf)>, Failure> {
    let Some(named) = scene.git_dir() else {
        return Ok(Some((ask_path(scene, "--git-dir").await?, ask_path(scene, "--git-common-dir").await?)));
    };
    match ask_path(scene, "--git-common-dir").await {
        Ok(common_dir) => Ok(Some((named.to_path_buf(), common_dir))),
        Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)) => Ok(None),
        Err(failure) => Err(failure),
    }
}

/// What only counts for a submodule that is not checked out: where git would write its files as soon as it is, and the folder of its hooks. That one can begin
/// at files that are not there yet, so the setting counts, not what is in the folder now.
fn of_kept(settings: &[Entry], git_dir: &Path) -> (Option<PathBuf>, Vec<Started>) {
    let own = |key: &'static str| settings.iter().filter(move |entry| is_own(entry.scope) && entry.key == key);
    let root = own("core.worktree").filter_map(|entry| bytes::path(&entry.value)).next_back();
    let hooks = own("core.hookspath").filter(|entry| !entry.value.is_empty()).map(|entry| (Some(entry.key.clone()), entry.value.clone()));
    (root.map(|place| where_it_leads(git_dir, &place)), hooks.collect())
}

fn too_many() -> Failure {
    Failure::with_details(FailureKind::Unknown, format!("More than {SUBMODULES_MAX} submodules."))
}

/// What `submodule.<name>.gitdir` says.
fn places_of_submodules(settings: &[Entry]) -> impl Iterator<Item = PathBuf> {
    let names_one = |entry: &&Entry| entry.key.starts_with("submodule.") && entry.key.ends_with(".gitdir");
    settings.iter().filter(names_one).filter_map(|entry| bytes::path(&entry.value))
}

fn loosened(entry: &Entry) -> Piece {
    let starts = Starts::Loosens { key: entry.key.clone(), value: shown(&entry.value) };
    Piece { program: Program { submodule: None, starts }, exact: vec![entry.value.clone()] }
}

/// The remotes of the repository that a push sends to more than one address: `git push` takes every `pushurl`, or every `url` if there is none.
fn sends(settings: &[Entry]) -> Vec<Piece> {
    let mut remotes = BTreeMap::<&str, [Vec<&[u8]>; 2]>::new();
    for entry in settings {
        let Some((remote, name)) = entry.key.strip_prefix("remote.").and_then(|rest| rest.rsplit_once('.')) else { continue };
        let list = match name {
            "pushurl" => 0,
            "url" => 1,
            _ => continue,
        };
        let addresses = &mut remotes.entry(remote).or_default()[list];
        // An empty one takes back those before it.
        if entry.value.is_empty() {
            addresses.clear();
        } else {
            addresses.push(&entry.value);
        }
    }
    let of_repository = |address: &[u8]| settings.iter().any(|entry| is_own(entry.scope) && entry.value == address);
    remotes
        .into_iter()
        .filter_map(|(remote, [push, both])| {
            let addresses = if push.is_empty() { both } else { push };
            (addresses.len() > 1 && addresses.iter().any(|address| of_repository(address))).then(|| Piece {
                program: Program {
                    submodule: None,
                    starts: Starts::Sends {
                        remote: remote.to_owned(),
                        addresses: addresses.iter().map(|address| shown(address)).collect(),
                    },
                },
                exact: addresses.iter().map(|address| address.to_vec()).collect(),
            })
        })
        .collect()
}

/// Where a path of the configuration leads, also if it is not there: what is there is followed, and the rest hangs below it.
fn where_it_leads(from: &Path, place: &Path) -> PathBuf {
    let mut whole = PathBuf::new();
    for part in bytes::real(from).join(place).components() {
        match part {
            Component::ParentDir => {
                whole.pop();
            }
            Component::CurDir => {}
            Component::Prefix(_) | Component::RootDir => whole.push(part),
            Component::Normal(_) => {
                whole.push(part);
                whole = bytes::real(&whole);
            }
        }
    }
    whole
}

/// The repositories at and below these folders, each with its name there. Every folder is looked into, also those of a repository: a name of a submodule
/// can have slashes, so one can lie inside of another. What can't be read whole is no answer. Where git runs outside of our sandbox, only what is `within` these
/// folders is known to be the same there, so nothing may lead out of them.
async fn kept_modules(roots: Vec<PathBuf>, within: Option<Vec<PathBuf>>) -> Result<BTreeMap<PathBuf, RepoPath>, Failure> {
    let named = roots.first().cloned().unwrap_or_default();
    let read = off_thread(move || {
        let (mut found, mut been) = (BTreeMap::new(), BTreeSet::new());
        let leads_out = |place: &Path| within.as_ref().is_some_and(|homes| !homes.iter().any(|home| place.starts_with(home)));
        for root in roots {
            let name = if root.ends_with("modules") {
                Vec::new()
            } else {
                bytes::of(root.file_name().unwrap_or(OsStr::new("submodule"))).to_vec()
            };
            let mut waiting = vec![(root, name)];
            while let Some((folder, name)) = waiting.pop() {
                // Links are followed, as git follows them.
                let real = dunce::canonicalize(&folder).unwrap_or_else(|_| where_it_leads(&folder, Path::new("")));
                if leads_out(&real) || (within.is_some() && real.is_symlink() && !folder.ends_with("HEAD")) {
                    return Err(io::Error::other("a submodule lies outside of the repository"));
                }
                if !real.is_dir() || !been.insert(real.clone()) {
                    continue;
                }
                if been.len() > MODULE_FOLDERS_MAX {
                    return Err(io::Error::other("too many folders where submodules are kept"));
                }
                if is_git_dir(&real) {
                    // A name that is no path is still one that has to be looked through.
                    let name = RepoPath::new(name.clone()).or_else(|_| RepoPath::new(b"modules".to_vec()));
                    found.insert(real.clone(), name.map_err(io::Error::other)?);
                }
                let entries = match real.read_dir() {
                    Ok(entries) => entries,
                    Err(error) if is_absent(&error) => continue,
                    Err(error) => return Err(error),
                };
                for entry in entries {
                    let entry = entry?;
                    let kind = entry.file_type()?;
                    if kind.is_dir() || kind.is_symlink() {
                        let own = entry.file_name();
                        let below = if name.is_empty() { bytes::of(&own).to_vec() } else { [&name[..], b"/", bytes::of(&own)].concat() };
                        waiting.push((entry.path(), below));
                    }
                }
            }
        }
        Ok(found)
    });
    read.await.map_err(|error| of_system(&named, &error))
}

/// As git reads it: only the ends of lines are cut off.
fn line_of(mut text: &[u8]) -> &[u8] {
    while let [rest @ .., b'\n' | b'\r'] = text {
        text = rest;
    }
    text
}

/// What git asks before it takes a folder for its own: `HEAD`, and objects and refs, which can lie in the folder that `commondir` names.
fn is_git_dir(folder: &Path) -> bool {
    let common = match fs::read(folder.join("commondir")) {
        Ok(named) => match bytes::path(line_of(&named)) {
            Some(named) => folder.join(named),
            None => return false,
        },
        Err(_) => folder.to_path_buf(),
    };
    folder.join("HEAD").symlink_metadata().is_ok() && common.join("objects").is_dir() && common.join("refs").is_dir()
}

fn files(root: PathBuf) -> Piece {
    Piece { program: Program { submodule: None, starts: Starts::Files { root } }, exact: Vec::new() }
}

fn shown(value: &[u8]) -> String {
    without_secrets(&bytes::text(value))
}

async fn settings(scene: &Scene) -> Result<Vec<Entry>, Failure> {
    let answer = scene.command("config").options(&["--list", "-z", "--show-scope", "--includes"]).limit(ANSWER_MAX).done().await?;
    Ok(config::parse_list(&answer.stdout)?)
}

/// The commands a rebase or a list of picks will start when it goes on (git-rebase(1), "INTERACTIVE MODE").
async fn waiting_commands(git_dir: PathBuf) -> Result<Vec<Started>, Failure> {
    let named = git_dir.clone();
    let read = off_thread(move || {
        let mut commands = Vec::new();
        for name in ["rebase-merge/git-rebase-todo", "sequencer/todo"] {
            let place = git_dir.join(name);
            // Git makes no links here. One could lead to another list where git runs, or to one that comes later.
            let real = name.split('/').fold(bytes::real(&git_dir), |place, part| place.join(part));
            if place.symlink_metadata().is_ok() && dunce::canonicalize(&place).ok().as_ref() != Some(&real) {
                return Err(io::Error::other("the list of the rebase lies elsewhere"));
            }
            match place.metadata() {
                // A pipe under this name would keep us waiting for ever.
                Ok(found) if !found.is_file() => return Err(io::Error::other("the list of the rebase is no file")),
                Ok(_) => {}
                Err(error) if is_absent(&error) => continue,
                Err(error) => return Err(error),
            }
            let mut list = Vec::new();
            File::open(place)?.take(TODO_MAX + 1).read_to_end(&mut list)?;
            if u64::try_from(list.len()).unwrap_or(u64::MAX) > TODO_MAX {
                return Err(io::Error::other("the list of the rebase is too long"));
            }
            commands.extend(commands_in(&list).map(|command| (None, command.to_vec())));
        }
        Ok(commands)
    });
    read.await.map_err(|error| of_system(&named, &error))
}

/// `exec command`, or `x command`.
fn commands_in(list: &[u8]) -> impl Iterator<Item = &[u8]> {
    list.split(|&byte| byte == b'\n').filter_map(|line| {
        let line = line.trim_ascii();
        let end = line.iter().position(u8::is_ascii_whitespace)?;
        matches!(&line[..end], b"exec" | b"x").then(|| line[end..].trim_ascii())
    })
}

/// Settings and commands with the files of the repository they name.
async fn with_scripts(commands: Vec<Started>, folders: Vec<PathBuf>) -> Result<Vec<Piece>, Failure> {
    if commands.is_empty() {
        return Ok(Vec::new());
    }
    let named = folders.first().cloned().unwrap_or_default();
    let read = off_thread(move || {
        let mut pieces = Vec::new();
        for (key, command) in commands {
            let (mut exact, mut scripts) = (vec![command.clone()], Vec::new());
            for file in files_in(&command, &folders) {
                exact.extend([bytes::of(file.as_os_str()).to_vec(), bytes::hash_of_file(&file)?.into_bytes()]);
                scripts.push(file);
            }
            let starts = match key {
                Some(key) => Starts::Setting { key, value: shown(&command), scripts },
                None => Starts::Rebase { command: shown(&command), scripts },
            };
            pieces.push(Piece { program: Program { submodule: None, starts }, exact });
        }
        Ok(pieces)
    });
    read.await.map_err(|error| of_system(&named, &error))
}

/// The files below these folders that a command of a shell names. The shell is not followed: every word that is the name of a file counts, with and
/// without the quotes around it.
fn files_in(command: &[u8], folders: &[PathBuf]) -> Vec<PathBuf> {
    let quotes = |byte: &u8| b"'\"`".contains(byte);
    let words = |byte: &u8| byte.is_ascii_whitespace() || b"'\"`;&|()<>=$,".contains(byte);
    let homes: Vec<_> = folders.iter().map(|folder| bytes::real(folder)).collect();
    let every: BTreeSet<&[u8]> = std::iter::once(command)
        .chain(command.split(quotes))
        .chain(command.split(words))
        .map(<[u8]>::trim_ascii)
        .filter(|word| !word.is_empty() && !word.contains(&0))
        .collect();
    let files: BTreeSet<PathBuf> = every
        .into_iter()
        .filter_map(bytes::path)
        .flat_map(|word| folders.iter().map(move |folder| folder.join(&word)))
        .filter_map(|file| dunce::canonicalize(file).ok())
        .filter(|file| file.is_file() && homes.iter().any(|home| file.starts_with(home)))
        .collect();
    files.into_iter().collect()
}

/// The submodules that stand in the index.
async fn submodules(scene: &Scene) -> Result<Vec<RepoPath>, Failure> {
    let answer = scene.command("ls-files").setting("core.fsmonitor=false").options(&["--stage", "-z"]).limit(ANSWER_MAX).done().await?;
    let mut paths: Vec<_> = answer
        .stdout
        .split(|&byte| byte == 0)
        .filter_map(|entry| entry.strip_prefix(b"160000 "))
        .filter_map(|entry| RepoPath::new(bytes::split_once(entry, b'\t')?.1).ok())
        .collect();
    paths.dedup();
    Ok(paths)
}

/// Whether the setting comes from the repository and not from the user.
fn is_own(scope: Scope) -> bool {
    matches!(scope, Scope::Local | Scope::Worktree)
}

/// Whether hooks are looked for where the repository says. Hooks in a folder the user set for all repositories are the user's own, but a path that is
/// not whole leads into each repository.
fn hooks_are_own(settings: &[Entry]) -> bool {
    settings.iter().rfind(|entry| entry.key == "core.hookspath").is_none_or(|entry| {
        let value = bytes::text(&entry.value);
        let whole = value.starts_with('~') || value.starts_with("%(prefix)") || Path::new(&value).is_absolute();
        is_own(entry.scope) || !whole
    })
}

/// Why a setting of a repository is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Meaning {
    /// Git, or Git LFS for it, would start something, or read more settings.
    Starts,
    /// It loosens a check or leads a connection elsewhere.
    Loosens,
}

/// What a setting of a repository means. The names come from git-config(1) of 2.98 and git-lfs-config(5); the section and the last part are in small
/// letters, as `git config --list` writes them. What only programs use that this app never starts (`difftool`, `mergetool`, `browser`, `sendemail` and the
/// like) is not in it.
fn meaning(key: &str, value: &[u8]) -> Option<Meaning> {
    let (section, rest) = key.split_once('.')?;
    let (middle, name) = rest.rsplit_once('.').map_or((None, rest), |(middle, name)| (Some(middle), name));
    let text = String::from_utf8_lossy(value);
    match (section, middle, name) {
        // Brings in another file: now, as soon as it is there, or when a branch or a remote of some name is.
        ("include" | "includeif", _, "path") => Some(Meaning::Starts),
        _ if starts_program(section, middle, name, &text) => Some(Meaning::Starts),
        _ if loosens(section, middle, name, &text) => Some(Meaning::Loosens),
        _ => None,
    }
}

/// What a fuzz target gives to what decides here.
#[cfg(fuzzing)]
pub(crate) fn fuzz(settings: &[Entry], list: &[u8]) {
    let _ = hooks_are_own(settings);
    for entry in settings {
        let _ = (meaning(&entry.key, &entry.value), decides_certificates(&entry.key), shown(&entry.value));
    }
    for command in commands_in(list) {
        let _ = files_in(command, &[]);
    }
}

fn starts_program(section: &str, middle: Option<&str>, name: &str, value: &str) -> bool {
    if value.is_empty() {
        return false;
    }
    match (section, middle, name) {
        // `true` is Git's own watcher of files.
        ("core", None, "fsmonitor") => !is_truth(value),
        ("core", None, "sshcommand" | "askpass" | "editor" | "gitproxy" | "alternaterefscommand" | "virtualfilesystem")
        | ("sequence", None, "editor")
        | ("diff", None, "external")
        | ("diff", Some(_), "command" | "textconv")
        | ("merge", Some(_), "driver")
        | ("credential", _, "helper")
        | ("gpg", _, "program")
        | ("gpg", Some(_), "defaultkeycommand")
        // `gc` runs by itself after a commit or a fetch.
        | ("gc", None, "recentobjectshook")
        // Its hooks are copied into every repository that is made from here, a submodule for one.
        | ("init", None, "templatedir")
        | ("hook", Some(_), "command")
        | ("trailer", Some(_), "command" | "cmd")
        | ("remote", Some(_), "uploadpack" | "receivepack" | "vcs") => true,
        // A strategy that Git does not know is started as `git merge-<name>`, and that can be an alias. A rebase that waits names its own.
        // And `git lfs` is an alias where Git LFS is not installed.
        ("alias", None, name) | ("alias", Some(name), "command") => name.starts_with("merge-") || name == "lfs",
        ("filter", Some(_), "clean" | "smudge" | "process") => !is_git_lfs(value),
        ("submodule", Some(_), "update") => value.starts_with('!'),
        ("lfs", Some(middle), "path") => middle.starts_with("customtransfer."),
        ("lfs", Some(middle), "clean" | "smudge") => middle.starts_with("extension."),
        _ => false,
    }
}

/// `http.<name>` or `http.<url>.<name>`.
fn decides_certificates(key: &str) -> bool {
    let name = key.rsplit_once('.').map_or("", |(_, name)| name);
    key.starts_with("http.") && (matches!(name, "sslverify" | "sslcainfo" | "sslcapath" | "sslbackend") || name.starts_with("schannel"))
}

fn loosens(section: &str, middle: Option<&str>, name: &str, value: &str) -> bool {
    // A value that is not plainly yes counts as no.
    let is_on = ["true", "yes", "on", "1"].iter().any(|word| value.eq_ignore_ascii_case(word));
    match (section, name) {
        ("http", "sslverify" | "schannelcheckrevoke") | ("credential", "protectprotocol" | "sanitizeprompt") => !is_on,
        (
            "http",
            "sslcainfo"
            | "sslcapath"
            | "sslcert"
            | "sslkey"
            | "sslversion"
            | "sslcipherlist"
            | "sslbackend"
            | "schannelusesslcainfo"
            | "pinnedpubkey"
            | "proxy"
            | "proxysslcainfo"
            | "proxysslcert"
            | "proxysslkey"
            | "curloptresolve"
            | "cookiefile"
            | "savecookies"
            | "extraheader"
            | "delegation"
            | "followredirects",
        ) => true,
        ("remote", "proxy") | ("gpg", "allowedsignersfile" | "revocationfile") => middle.is_some(),
        ("protocol", "allow") => !value.eq_ignore_ascii_case("never"),
        _ => false,
    }
}

fn is_truth(value: &str) -> bool {
    ["true", "false", "yes", "no", "on", "off", "1", "0"].iter().any(|word| value.eq_ignore_ascii_case(word))
}

/// What `git lfs install --local` writes, to the letter: it starts the user's own Git LFS and nothing of the repository.
fn is_git_lfs(value: &str) -> bool {
    [
        "git-lfs clean -- %f",
        "git-lfs smudge -- %f",
        "git-lfs filter-process",
        "git-lfs smudge --skip -- %f",
        "git-lfs filter-process --skip",
    ]
    .contains(&value)
}

/// The files in the folder that git would start, each with the hash of its content, as they are where git runs.
async fn hooks(git: &Git, folder: PathBuf) -> Result<Vec<Piece>, Failure> {
    let named = folder.clone();
    let found = match git.host() {
        Some(host) => host.hooks(&folder).await,
        None => off_thread(move || hooks_here(folder)).await,
    };
    let piece = |(file, content): (PathBuf, Option<String>)| {
        let content = content.unwrap_or_default();
        let exact = vec![content.clone().into_bytes()];
        Piece { program: Program { submodule: None, starts: Starts::Hook { file, content } }, exact }
    };
    Ok(found.map_err(|error| of_system(&named, &error))?.into_iter().map(piece).collect())
}

/// Without a hash it is a link that leads to nothing.
fn hooks_here(folder: PathBuf) -> io::Result<Vec<(PathBuf, Option<String>)>> {
    let leads_nowhere = |place: &Path| {
        place.symlink_metadata().is_ok_and(|found| found.is_symlink()) && matches!(place.metadata(), Err(error) if is_absent(&error))
    };
    let entries = match folder.read_dir() {
        Ok(entries) => entries,
        Err(error) if is_absent(&error) => return Ok(if leads_nowhere(&folder) { vec![(folder, None)] } else { Vec::new() }),
        Err(error) => return Err(error),
    };
    let mut found = Vec::new();
    for entry in entries {
        let file = entry?.path();
        // Names are not compared with a list: a new version of Git has new hooks.
        if file.extension().is_some_and(|ending| ending == "sample") {
            continue;
        }
        if is_program(&file) {
            let content = bytes::hash_of_file(&file)?;
            found.push((file, Some(content)));
        } else if leads_nowhere(&file) {
            found.push((file, None));
        }
    }
    Ok(found)
}

async fn off_thread<T: Send + 'static>(read: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(read).await.unwrap_or_else(|error| Err(io::Error::other(error)))
}

fn is_absent(error: &io::Error) -> bool {
    matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn entry(scope: Scope, key: &str, value: &str) -> Entry {
        Entry { scope, key: key.into(), value: value.into() }
    }

    #[test]
    fn settings_that_start_something() {
        for (key, value) in [
            ("core.fsmonitor", ".git/watch"),
            ("core.sshcommand", "ssh -i key"),
            ("core.gitproxy", "x"),
            ("filter.evil.clean", "x"),
            ("filter.lfs.process", "git-lfs filter-process; x"),
            ("filter.a.b.smudge", "x"),
            ("diff.external", "x"),
            ("diff.png.textconv", "x"),
            ("merge.own.driver", "x %O"),
            ("credential.helper", "!x"),
            ("credential.https://git.example.helper", "x"),
            ("gpg.program", "x"),
            ("gpg.ssh.program", "x"),
            ("gpg.ssh.defaultkeycommand", "x"),
            ("gc.recentobjectshook", "x"),
            ("init.templatedir", "x"),
            ("hook.lint.command", "x"),
            ("alias.merge-own", "!x"),
            ("alias.merge-own.command", "!x"),
            ("submodule.a.update", "!x"),
            ("remote.origin.uploadpack", "x"),
            ("lfs.customtransfer.own.path", "x"),
            ("lfs.extension.own.clean", "x"),
            ("include.path", ""),
            ("include.path", "not-there-yet"),
            ("includeif.onbranch:main.path", "x"),
        ] {
            assert_eq!(meaning(key, value.as_bytes()), Some(Meaning::Starts), "{key}");
        }
    }

    #[test]
    fn settings_that_loosen_a_check() {
        for (key, value) in [
            ("http.sslverify", "false"),
            ("http.sslverify", ""),
            ("http.https://git.example/.sslverify", "0"),
            ("http.sslcainfo", "x"),
            ("http.https://git.example.sslcapath", "x"),
            ("http.proxy", "http://evil.example"),
            ("http.curloptresolve", "git.example:443:192.0.2.1"),
            ("http.cookiefile", "x"),
            ("http.savecookies", "true"),
            ("http.extraheader", "a: b"),
            ("remote.origin.proxy", "x"),
            ("credential.protectprotocol", "false"),
            ("credential.https://git.example.protectprotocol", "no"),
            ("gpg.ssh.allowedsignersfile", "x"),
            ("protocol.ext.allow", "always"),
            ("protocol.allow", "user"),
        ] {
            assert_eq!(meaning(key, value.as_bytes()), Some(Meaning::Loosens), "{key}");
        }
    }

    #[test]
    fn settings_that_mean_nothing() {
        for (key, value) in [
            ("core.fsmonitor", "true"),
            ("core.fsmonitor", ""),
            ("core.bare", "false"),
            ("filter.lfs.process", "git-lfs filter-process"),
            ("filter.lfs.required", "true"),
            ("credential.helper", ""),
            ("credential.protectprotocol", "true"),
            ("http.sslverify", "true"),
            ("http.postbuffer", "1"),
            ("protocol.ext.allow", "never"),
            ("protocol.version", "2"),
            ("submodule.a.update", "rebase"),
            ("remote.origin.url", "https://git.example/a"),
            ("diff.png.binary", "true"),
            ("lfs.https://git.example.access", "basic"),
            ("branch.driver.merge", "refs/heads/driver"),
            ("alias.last", "!x"),
            ("nonsense", "x"),
        ] {
            assert_eq!(meaning(key, value.as_bytes()), None, "{key}");
        }
        assert_eq!(meaning("filter.lfs.process", b"git-lfs filter-process\xff"), Some(Meaning::Starts));
    }

    #[test]
    fn whose_hooks_they_are() {
        let of = |scope, value: &str| hooks_are_own(&[entry(scope, "core.hookspath", value)]);
        assert!(hooks_are_own(&[]));
        assert!(of(Scope::Local, "/srv/hooks"));
        assert!(of(Scope::Global, ".githooks"));
        assert!(!of(Scope::Global, "~/hooks"));
        #[cfg(unix)]
        assert!(!of(Scope::System, "/etc/hooks"));
    }

    fn setting(key: &str, value: &[u8]) -> Piece {
        let starts = Starts::Setting { key: key.into(), value: shown(value), scripts: Vec::new() };
        Piece { program: Program { submodule: None, starts }, exact: vec![value.to_vec()] }
    }

    #[test]
    fn the_hash_stands_for_exactly_this_list() {
        let one = [setting("a", b"bc"), setting("d", b"e")];
        assert_eq!(hash(&one), hash(&one.clone()));
        assert_eq!(hash(&one).len(), 64);
        for other in [vec![setting("ab", b"c"), setting("d", b"e")], vec![setting("a", b"bc")], vec![]] {
            assert_ne!(hash(&one), hash(&other));
        }
        // Both are shown in the same way.
        assert_ne!(hash(&[setting("a", b"\xff")]), hash(&[setting("a", b"\xfe")]));
        assert_ne!(hash(&[setting("a", b"https://a:b@c")]), hash(&[setting("a", b"https://a:x@c")]));
    }

    #[test]
    fn less_than_agreed_is_agreed() {
        let layout = |name: &str| Layout {
            root: None,
            git_dir: name.into(),
            common_dir: name.into(),
            bare: true,
            linked: false,
            elsewhere: false,
            objects: crate::ObjectFormat::Sha1,
            shallow: false,
            sparse: false,
            partial: false,
        };
        let programs = |pieces: &[Piece]| Programs::new(pieces.to_vec(), &layout("a"));
        let agreed = programs(&[setting("a", b"x"), setting("b", b"y")]);
        assert!(programs(&[]).is_within(&agreed) && programs(&[setting("b", b"y")]).is_within(&agreed));
        assert!(!programs(&[setting("b", b"z")]).is_within(&agreed));
        assert!(!agreed.is_within(&programs(&[])));
    }

    #[test]
    fn whose_certificates_count_is_told_by_every_such_setting() {
        for name in ["sslverify", "sslcainfo", "sslcapath", "sslbackend", "schannelusesslcainfo", "schannelcheckrevoke"] {
            for key in [format!("http.{name}"), format!("http.https://git.example/a.{name}")] {
                assert_eq!(meaning(&key, b"no"), Some(Meaning::Loosens), "{key}");
                assert!(decides_certificates(&key), "{key}");
            }
        }
        for key in ["http.proxy", "http.curloptresolve", "http", "sslverify", "remote.http.sslverify"] {
            assert!(!decides_certificates(key), "{key}");
        }
    }

    #[test]
    fn commands_of_a_rebase() {
        let list = b"pick 12 exec this\nexec make test\n  x\ttrue \n# exec no\nexec\nbreak\nexecute x\n";
        assert_eq!(commands_in(list).collect::<Vec<_>>(), [&b"make test"[..], b"true"]);
    }

    #[test]
    fn files_a_command_names() {
        let folder = tempfile::tempdir().unwrap();
        let root = bytes::real(folder.path()).join("boat");
        std::fs::create_dir_all(root.join("tools")).unwrap();
        for name in ["tools/a.sh", "tools/two words", "../outside"] {
            std::fs::write(root.join(name), "x").unwrap();
        }
        let find = |command: &str| files_in(command.as_bytes(), std::slice::from_ref(&root));
        let a = [root.join("tools/a.sh")];
        for command in ["tools/a.sh", "sh ./tools/a.sh -x", "X=1;tools/a.sh|cat", "'tools/a.sh' %f", "cd . && tools/../tools/a.sh"] {
            assert_eq!(find(command), a, "{command}");
        }
        assert_eq!(find(&format!("sh {}/tools/a.sh", root.display())), a);
        assert_eq!(find("sh 'tools/two words'"), [root.join("tools/two words")]);
        for command in ["", "tools", "cat ../outside", "tools/none", "/etc/passwd"] {
            assert_eq!(find(command), Vec::<PathBuf>::new(), "{command}");
        }
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(key in "[a-z.]{0,30}", value in proptest::collection::vec(any::<u8>(), 0..30)) {
            let _ = (meaning(&key, &value), commands_in(&value).count(), files_in(&value, &["/nowhere".into()]));
        }
    }
}
