//! What a stranger's repository would do beyond keeping files: programs named in its own configuration, its hooks, the commands of a rebase that waits in it,
//! settings that loosen a check, and a folder of files that is not its own.
//!
//! A clone brings none of them, a folder that was copied or unpacked may. They are found with `git config --list` and `git ls-files --stage`, which
//! start nothing, before any command that could. Submodules count too: `git status` looks into each with that one's own configuration. So do those that
//! only lie in `.git/modules`: neither the index nor a folder has to name one of them, and as soon as a commit from the remote does, git uses it as it is.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs::File,
    io::{self, Read as _},
    iter,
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
/// More files and folders than this where submodules are kept are not looked through; such a repository can't be opened.
const KEPT_MAX: usize = 1_000_000;
/// Git reads no longer file in the place of a repository (1 MB, `setup.c`).
const GITFILE_MAX: u64 = 1 << 20;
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
    // What was looked through: the own folder of git and that of the files, with every link on them followed. Two folders of files can share one of git, and each
    // can have other repositories in it. And where git keeps submodules.
    let (mut known, mut modules, mut search) = (BTreeSet::new(), Vec::new(), Search::default());
    // Where the files of a submodule may lie. Of a further worktree, those of the main one too.
    let homes: Vec<_> =
        layout.root.iter().map(PathBuf::as_path).chain(layout.common_dir.parent().filter(|_| layout.linked)).map(bytes::real).collect();
    let own_folders = own_folders(scene, layout).await?;
    let mut seen = 0;
    loop {
        let Some(Looked { scene, submodule, is_kept }) = waiting.pop() else {
            // Those that a folder of files leads to come first, as they have a name that the user knows.
            let (roots, own, is_apart) = (std::mem::take(&mut modules), own_folders.clone(), scene.git().host().is_some());
            let found;
            (search, found) = search.go_on(roots, own, is_apart).await?;
            waiting.extend(found.into_iter().filter(|(git_dir, _)| !known.iter().any(|(own, _)| own == git_dir)).map(|(git_dir, name)| {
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
        let real = bytes::real(&git_dir);
        // One that is checked out has the name it has when it is not, so that a switch to a commit without it is no new question.
        let submodule = submodule.map(|path| name_where_kept(&real, &own_folders).unwrap_or(path));
        if !known.insert((real, bytes::real(scene.folder()))) {
            continue;
        }
        modules.extend([git_dir.join("modules"), common_dir.join("modules")].map(Root::Below));
        let is_bare = is_kept || (submodule.is_none() && layout.bare);
        let mut with_files = (!is_bare).then(|| scene.clone());
        // Where the files of its own submodules lie: below the folder that leads to it, and below the one its configuration names.
        let mut homes_of_parts = vec![scene.folder().to_path_buf()];
        let mut found = Vec::new();
        if submodule.is_none() && layout.elsewhere {
            found.extend(layout.root.clone().map(files));
        }
        let settings = settings(&scene).await?;
        if !is_bare && settings.iter().any(|entry| is_own(entry.scope) && entry.key == "core.worktree") {
            let root = ask_path(&scene, "--show-toplevel").await?;
            if bytes::real(&root) != bytes::real(scene.folder()) {
                homes_of_parts.push(root.clone());
                found.push(files(root));
            }
        }
        // Where a submodule is kept, if not below `modules` (`extensions.submodulePathConfig`).
        modules.extend(
            places_of_submodules(&settings).flat_map(|place| [scene.folder().join(&place), git_dir.join(&place)]).map(Root::Itself),
        );
        found.extend(sends(&settings));
        // Where the files a command names can lie, and what waits: only the repository itself is ever told to go on.
        let mut folders = vec![scene.folder().to_path_buf()];
        let mut commands = Vec::new();
        if submodule.is_none() {
            folders.extend([layout.git_dir.clone(), layout.common_dir.clone()]);
            commands = waiting_commands(layout.git_dir.clone()).await?;
        }
        if submodule.is_some() {
            let (root, hooks) = of_submodule(&settings, &git_dir);
            commands.extend(hooks);
            if is_kept {
                found.extend(root.clone().filter(|root| !homes.iter().any(|home| root.starts_with(home))).map(files));
                // Its files can still be there, with others in them: git leaves the folder when it takes the submodule out of the index.
                let left = root.clone().filter(|root| root.is_dir());
                homes_of_parts = left.iter().cloned().collect();
                with_files = left.map(|root| Scene::named(scene.git(), Named { git_dir: git_dir.clone(), root: Some(root) }));
                folders.extend(root);
            }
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
            found.extend(hooks(scene.git(), folder_of_hooks(&scene).await?).await?);
        }
        pieces.extend(found.into_iter().map(|mut piece| {
            piece.program.submodule.clone_from(&submodule);
            piece
        }));
        let Some(scene) = with_files else { continue };
        let parts = parts_of(&scene, &homes_of_parts, submodule.as_ref()).await?;
        seen += parts.len();
        if seen > SUBMODULES_MAX {
            return Err(too_many());
        }
        waiting.extend(parts);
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

/// The submodules that the index names and that are there, in each of the folders where they can lie.
async fn parts_of(scene: &Scene, homes: &[PathBuf], outer: Option<&RepoPath>) -> Result<Vec<Looked>, Failure> {
    let mut parts = Vec::new();
    for path in submodules(scene).await? {
        // One that was never fetched has nothing, and a look there would find the repository around it. One with a name that Git would refuse is looked at too.
        let folders = homes.iter().filter_map(|home| bytes::placed(home, &path));
        for folder in folders.filter(|folder| folder.join(".git").symlink_metadata().is_ok()) {
            let whole = outer.and_then(|outer| RepoPath::new([outer.as_bytes(), b"/", path.as_bytes()].concat()).ok());
            let submodule = Some(whole.unwrap_or_else(|| path.clone()));
            parts.push(Looked { scene: Scene::new(scene.git(), folder), submodule, is_kept: false });
        }
    }
    Ok(parts)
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

/// The name of a folder below `modules`, if it lies there.
fn name_where_kept(git_dir: &Path, own_folders: &[PathBuf]) -> Option<RepoPath> {
    let below = own_folders.iter().find_map(|own| git_dir.strip_prefix(own.join("modules")).ok())?;
    let parts: Vec<_> = below.components().map(|part| bytes::of(part.as_os_str())).collect();
    RepoPath::new(parts.join(&b'/')).ok()
}

/// What counts for a submodule beside the rest: where git would write its files if it is not checked out, and the folder of its hooks. That one can begin at
/// files that are not there yet, so the setting counts, not only what is in the folder now.
fn of_submodule(settings: &[Entry], git_dir: &Path) -> (Option<PathBuf>, Vec<Started>) {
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
        // An empty one takes back those before it only since Git 2.46, so each counts.
        if !entry.value.is_empty() {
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
pub(crate) fn where_it_leads(from: &Path, place: &Path) -> PathBuf {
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

/// Where a submodule can be kept.
enum Root {
    /// At any depth below this folder, as its name can have slashes: one can lie inside of another.
    Below(PathBuf),
    /// Only there: the configuration names it.
    Itself(PathBuf),
}

/// The search for what may be a repository where submodules are kept. What was seen and how much that was counts for all of it, as one can name others.
#[derive(Default)]
struct Search {
    been: BTreeSet<PathBuf>,
    count: usize,
}

impl Search {
    /// What may be a repository there, with its name; git itself says whether it is one. Every folder is looked into, also those of a repository. Links and files
    /// that lead to one are followed, as git follows them, but nothing is searched outside of the repository's `own` folders or the folder where the search began:
    /// a link that leads there is a reason not to open it. If git runs `apart`, outside of our sandbox, only the own folders are known to be the same there. What
    /// can't be read whole is no answer.
    async fn go_on(mut self, roots: Vec<Root>, own: Vec<PathBuf>, is_apart: bool) -> Result<(Self, BTreeMap<PathBuf, RepoPath>), Failure> {
        let named = own.first().cloned().unwrap_or_default();
        let read = off_thread(move || {
            let mut found = BTreeMap::new();
            for root in roots {
                match root {
                    Root::Itself(place) => {
                        let real = where_it_leads(&place, Path::new(""));
                        let name = real.file_name().map_or_else(|| b"submodule".to_vec(), |name| bytes::of(name).to_vec());
                        let target = named_in_file(&place)?.map(|target| where_it_leads(&target, Path::new("")));
                        for folder in iter::once(real).chain(target) {
                            if is_apart && !is_within(&folder, &own) {
                                return Err(leads_out());
                            }
                            note(&mut found, folder, &name)?;
                        }
                    }
                    Root::Below(place) => {
                        let mut homes = own.clone();
                        // Of a submodule that is kept elsewhere. A link in the place of the folder is not where the search may begin.
                        if !is_apart && !place.is_symlink() {
                            homes.push(bytes::real(&place));
                        }
                        self.below(place, &homes, is_apart, &mut found)?;
                    }
                }
            }
            Ok((self, found))
        });
        read.await.map_err(|error| of_system(&named, &error))
    }

    fn below(&mut self, root: PathBuf, homes: &[PathBuf], is_apart: bool, found: &mut BTreeMap<PathBuf, RepoPath>) -> io::Result<()> {
        let mut waiting = vec![(Vec::new(), root)];
        while let Some((name, place)) = waiting.pop() {
            self.count += 1;
            if self.count > KEPT_MAX {
                return Err(io::Error::other("too many files where submodules are kept"));
            }
            let real = dunce::canonicalize(&place).unwrap_or_else(|_| where_it_leads(&place, Path::new("")));
            if real.is_file() {
                // Git follows no second one, so what it names is a folder or nothing.
                if let Some(target) = named_in_file(&place)?.map(|target| where_it_leads(&target, Path::new(""))) {
                    if is_apart && !is_within(&target, homes) {
                        return Err(leads_out());
                    }
                    note(found, target, &name)?;
                }
                continue;
            }
            // A link that leads nowhere here can lead somewhere outside of the sandbox. `HEAD` was one in old times.
            let is_lost = is_apart && real.is_symlink() && !place.ends_with("HEAD");
            if is_lost || (real.is_dir() && !is_within(&real, homes)) {
                return Err(leads_out());
            }
            if !real.is_dir() || !self.been.insert(real.clone()) {
                continue;
            }
            note(found, real.clone(), &name)?;
            let entries = match real.read_dir() {
                Ok(entries) => entries,
                Err(error) if is_absent(&error) => continue,
                Err(error) => return Err(error),
            };
            for entry in entries {
                let own = entry?.file_name();
                let below = if name.is_empty() { bytes::of(&own).to_vec() } else { [&name[..], b"/", bytes::of(&own)].concat() };
                waiting.push((below, real.join(own)));
            }
        }
        Ok(())
    }
}

fn is_within(place: &Path, homes: &[PathBuf]) -> bool {
    homes.iter().any(|home| place.starts_with(home))
}

fn leads_out() -> io::Error {
    io::Error::other("the way to a submodule leads out of the repository")
}

/// Keeps a folder that may be a repository.
fn note(found: &mut BTreeMap<PathBuf, RepoPath>, folder: PathBuf, name: &[u8]) -> io::Result<()> {
    if may_be_git_dir(&folder) {
        // A name that is no path is still one that has to be looked through.
        let name = RepoPath::new(name.to_vec()).or_else(|_| RepoPath::new(b"modules".to_vec()));
        found.insert(folder, name.map_err(io::Error::other)?);
    }
    Ok(())
}

/// Where a file leads that stands in the place of a repository (gitrepository-layout(5), "gitdir: <path>"). Git reads it up to a zero byte, and begins at the
/// folder of the name it was given, also if that is a link to the file.
pub(crate) fn named_in_file(file: &Path) -> io::Result<Option<PathBuf>> {
    const SIGN: &[u8] = b"gitdir: ";
    // A pipe would keep us waiting for ever.
    if !file.is_file() {
        return Ok(None);
    }
    let mut opened = match File::open(file) {
        Ok(opened) => opened,
        Err(error) if is_absent(&error) => return Ok(None),
        Err(error) => return Err(error),
    };
    let mut text = Vec::new();
    opened.by_ref().take(SIGN.len() as u64).read_to_end(&mut text)?;
    if text != SIGN {
        return Ok(None);
    }
    text.clear();
    opened.take(GITFILE_MAX).read_to_end(&mut text)?;
    let mut text = text.split(|&byte| byte == 0).next().unwrap_or_default();
    while let [rest @ .., b'\n' | b'\r'] = text {
        text = rest;
    }
    let target = bytes::path(text).ok_or_else(|| io::Error::other("a submodule in a folder that is not Unicode"))?;
    Ok(Some(file.parent().unwrap_or(file).join(target)))
}

/// Whether git could take a folder for its own: it asks for `HEAD`, and for objects and refs, which can lie in the folder that `commondir` names. Of which kind
/// they are and where that leads is for git to judge, not for us.
fn may_be_git_dir(folder: &Path) -> bool {
    let has = |name: &str| folder.join(name).symlink_metadata().is_ok();
    has("HEAD") && (has("commondir") || (has("objects") && has("refs")))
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
pub(crate) async fn submodules(scene: &Scene) -> Result<Vec<RepoPath>, Failure> {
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
        // We don't look into the home of the user for a submodule.
        ("submodule", Some(_), "gitdir") => value.starts_with('~'),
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

/// The hooks of Git LFS, in the order in which it makes them (`lfs/hook.go`). It stops at the first that is somebody else's.
pub(crate) const HOOKS_OF_LFS: [&str; 4] = ["pre-push", "post-checkout", "post-commit", "post-merge"];

/// What Git LFS writes into the hook of this name (`hookBaseContent` in its `lfs/hook.go`, 3.7.1). Older versions write another sentence. Such a hook counts as one of the user's.
pub(crate) fn hook_of_lfs(name: &str) -> String {
    let missing = "This repository is configured for Git LFS but 'git-lfs' was not found on your path. If you no longer wish to use Git LFS, remove this hook by deleting the";
    let place = "file in the hooks directory (set by 'core.hookspath'; usually '.git/hooks').";
    format!(
        "#!/bin/sh\ncommand -v git-lfs >/dev/null 2>&1 || {{ printf >&2 \"\\n%s\\n\\n\" \"{missing} '{name}' {place}\"; exit 2; }}\ngit lfs {name} \"$@\"\n"
    )
}

/// Whether this is such a hook, to the letter. It starts the user's own Git LFS, as the filters of [`is_git_lfs`] do, and nobody is asked about it: Git LFS makes these hooks by itself
/// when it takes or brings the first file, so each clone that has large files would bring the question.
fn is_hook_of_lfs(file: &Path, hash: &str) -> bool {
    HOOKS_OF_LFS
        .into_iter()
        .any(|name| file.file_name().is_some_and(|own| own == name) && hash == bytes::hash_of(hook_of_lfs(name).as_bytes()))
}

/// Where git looks for the hooks.
pub(crate) async fn folder_of_hooks(scene: &Scene) -> Result<PathBuf, Failure> {
    let folder = scene.command("rev-parse").options(&["--path-format=absolute", "--git-path", "hooks"]).done().await?;
    Ok(bytes::path(bytes::one_answer(&folder.stdout)).ok_or(bytes::Malformed("a folder that is not Unicode"))?)
}

/// Husky 9 (<https://typicode.github.io/husky>) lets git look for hooks in `.husky/_`. Each one there only starts `h` beside it, and that runs the file of the same name in
/// `.husky` with a shell, whether it may run or not. So a folder of this name has files that count beside it, in the folder around it.
pub(crate) fn beside(hooks: &Path) -> Option<&Path> {
    hooks.parent().filter(|_| hooks.file_name().is_some_and(|name| name == "_"))
}

/// The files in the folder that git would start, each with the hash of its content, as they are where git runs. With those of Husky behind them: see [`beside`].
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
    let is_asked_about = |(file, content): &(PathBuf, Option<String>)| !content.as_ref().is_some_and(|hash| is_hook_of_lfs(file, hash));
    Ok(found.map_err(|error| of_system(&named, &error))?.into_iter().filter(is_asked_about).map(piece).collect())
}

/// Without a hash it is a link that leads to nothing. `run/host.rs` has the same as a script.
fn hooks_here(folder: PathBuf) -> io::Result<Vec<(PathBuf, Option<String>)>> {
    let leads_nowhere = |place: &Path| {
        place.symlink_metadata().is_ok_and(|found| found.is_symlink()) && matches!(place.metadata(), Err(error) if is_absent(&error))
    };
    let entries = match folder.read_dir() {
        Ok(entries) => entries,
        Err(error) if is_absent(&error) => return Ok(if leads_nowhere(&folder) { vec![(folder, None)] } else { Vec::new() }),
        Err(error) => return Err(error),
    };
    let beside = beside(&folder);
    let mut found = Vec::new();
    // Whatever its mode: a shell reads it.
    let read = |file: PathBuf| -> io::Result<Option<(PathBuf, Option<String>)>> {
        Ok(if file.is_file() {
            let content = bytes::hash_of_file(&file)?;
            Some((file, Some(content)))
        } else if leads_nowhere(&file) {
            Some((file, None))
        } else {
            None
        })
    };
    for entry in entries {
        let file = entry?.path();
        // Names are not compared with a list: a new version of Git has new hooks.
        if file.extension().is_some_and(|ending| ending == "sample") {
            continue;
        }
        let runs = is_program(&file);
        if let Some((around, name)) = beside.zip(file.file_name()).filter(|_| runs) {
            found.extend(read(around.join(name))?);
        }
        let is_between = beside.is_some() && file.file_name().is_some_and(|name| name == "h");
        if runs || is_between || !file.is_file() {
            found.extend(read(file)?);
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

    /// Outside of our sandbox another repository can lie there than the one we see, or one where we see nothing.
    #[tokio::test]
    async fn apart_from_git_nothing_leads_out() {
        let home = tempfile::tempdir().unwrap();
        let own = bytes::real(home.path()).join("own");
        std::fs::create_dir_all(own.join("modules")).unwrap();
        for (target, is_fine) in [("modules", true), ("../elsewhere", false)] {
            let file = own.join("file");
            std::fs::write(&file, format!("gitdir: {target}\n")).unwrap();
            let roots = || vec![Root::Itself(file.clone())];
            assert_eq!(Search::default().go_on(roots(), vec![own.clone()], true).await.is_ok(), is_fine, "{target}");
            assert!(Search::default().go_on(roots(), vec![own.clone()], false).await.is_ok(), "{target}");
        }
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
    fn only_the_very_hooks_of_git_lfs_are_known() {
        let known = |file: &str, text: &str| is_hook_of_lfs(Path::new(file), &bytes::hash_of(text.as_bytes()));
        for name in HOOKS_OF_LFS {
            let own = hook_of_lfs(name);
            assert!(known(&format!("/a/.git/hooks/{name}"), &own));
            assert!(!known("/a/.git/hooks/pre-commit", &own));
            assert!(!known(&format!("/a/.git/hooks/{name}"), &format!("{own}x\n")));
        }
        assert!(!known("/a/.git/hooks/pre-push", &hook_of_lfs("post-merge")));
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
