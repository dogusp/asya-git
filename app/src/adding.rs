//! How a repository comes into the list, as far as it is no matter of Git: what was typed for a folder or an address, the files a new one begins
//! with, and the repositories of an account.

use std::path::{Path, PathBuf};

use asya_for_git_core::NewLocalRepository;
use asya_for_git_model::{CommitText, Progress, RemoteAddress, RemoteRepository, RepoPath, Stage, Visibility};
use asya_for_git_system::folders::Folders;

use crate::{rows, shown};

/// Where repositories go as long as nothing else was chosen.
pub(crate) fn usual_folder() -> String {
    Folders::of_this_user().map(|folders| folders.repositories.display().to_string()).unwrap_or_default()
}

/// The folder that was typed: whole, or from the home folder with a tilde.
pub(crate) fn folder(typed: &str) -> Result<PathBuf, String> {
    folder_from(typed, std::env::home_dir())
}

fn folder_from(typed: &str, home: Option<PathBuf>) -> Result<PathBuf, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Choose a folder.".into());
    }
    let of_home = typed.strip_prefix('~').filter(|rest| rest.is_empty() || rest.starts_with(['/', '\\']));
    let folder = match (of_home, home) {
        (Some(rest), Some(home)) => home.join(rest.trim_start_matches(['/', '\\'])),
        _ => PathBuf::from(typed),
    };
    if folder.is_absolute() { Ok(folder) } else { Err("Type the whole path of the folder.".into()) }
}

/// What the folder of a repository with this name is called. What a service or a system would not take becomes a hyphen, as at GitHub.
pub(crate) fn folder_name(name: &str) -> String {
    let allowed = |letter: char| letter.is_alphanumeric() || ['.', '-', '_'].contains(&letter);
    let mut made = String::new();
    for letter in name.trim().chars().map(|letter| if allowed(letter) { letter } else { '-' }) {
        if letter != '-' || !made.ends_with('-') {
            made.push(letter);
        }
    }
    // Windows drops a dot at the end, and names of dots alone are no names.
    made.trim_end_matches('.').to_owned()
}

/// The address that was typed: a whole one, or `owner/name` for one at GitHub.
pub(crate) fn address(typed: &str) -> Result<RemoteAddress, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Type the address of a repository, or owner/name for one at GitHub.".into());
    }
    let is_word = |part: &str| {
        let good = |letter: char| letter.is_ascii_alphanumeric() || ['.', '-', '_'].contains(&letter);
        !part.is_empty() && !part.starts_with(['.', '-']) && part.chars().all(good)
    };
    let is_short = typed.split_once('/').is_some_and(|(owner, name)| is_word(owner) && is_word(name));
    let whole = if is_short { format!("https://github.com/{typed}") } else { typed.to_owned() };
    RemoteAddress::parse(&whole).map_err(|error| {
        let text = error.to_string();
        let mut letters = text.chars();
        letters.next().map(|first| format!("{}{}.", first.to_uppercase(), letters.as_str())).unwrap_or_default()
    })
}

/// Files that Git is not to look at, for the usual kinds of projects. They are short on purpose: what every project of the kind makes by itself.
pub(crate) const IGNORES: [(&str, &str); 9] = [
    ("None", ""),
    (
        "C and C++",
        "# Built\n/build/\n/cmake-build-*/\n*.o\n*.obj\n*.a\n*.lib\n*.so\n*.dylib\n*.dll\n*.exe\n\n# CMake\nCMakeCache.txt\nCMakeFiles/\nCMakeUserPresets.json\n",
    ),
    ("Go", "# Built\n/bin/\n*.exe\n*.test\n*.out\n\n# Workspaces of one computer\ngo.work\ngo.work.sum\n\n# Secrets\n.env\n"),
    ("Java", "# Built\n/target/\n/build/\n/out/\n*.class\n*.jar\n\n# Gradle\n.gradle/\n!gradle/wrapper/gradle-wrapper.jar\n"),
    (".NET", "# Built\n[Bb]in/\n[Oo]bj/\n[Dd]ebug/\n[Rr]elease/\n*.nupkg\n\n# Visual Studio\n.vs/\n*.user\n*.suo\n"),
    (
        "Node",
        "# Packages\nnode_modules/\n\n# Built\ndist/\ncoverage/\n*.tsbuildinfo\n\n# Logs\n*.log\n\n# Secrets\n.env\n.env.*\n!.env.example\n",
    ),
    (
        "Python",
        "# Built\n__pycache__/\n*.py[cod]\n/build/\n/dist/\n*.egg-info/\n\n# Environments\n.venv/\nvenv/\n\n# Tools\n.pytest_cache/\n.mypy_cache/\n.ruff_cache/\n.coverage\n\n# Secrets\n.env\n",
    ),
    ("Rust", "# Built\n/target/\n**/*.rs.bk\n*.pdb\n"),
    ("Swift and Xcode", "# Built\n.build/\nbuild/\nDerivedData/\n\n# Xcode\nxcuserdata/\n*.xcuserstate\n"),
];

/// Licences, with `{year}` and `{name}` where they want them.
pub(crate) const LICENCES: [(&str, &str); 5] = [
    ("None", ""),
    ("MIT", include_str!("../resources/licences/MIT.txt")),
    ("Apache 2.0", include_str!("../resources/licences/Apache-2.0.txt")),
    ("GNU GPL 3.0", include_str!("../../LICENSE")),
    ("BSD 3-Clause", include_str!("../resources/licences/BSD-3-Clause.txt")),
];

/// The form for a new repository.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Form {
    pub(crate) name: String,
    pub(crate) description: String,
    /// The folder in which that of the repository is made.
    pub(crate) parent: PathBuf,
    pub(crate) has_readme: bool,
    /// Places in [`IGNORES`] and [`LICENCES`].
    pub(crate) ignore: usize,
    pub(crate) licence: usize,
    /// A folder that is there, in which one is to be created. It keeps its name, whatever that is.
    pub(crate) existing: Option<PathBuf>,
}

/// The name and the place of a folder that was handed over. None if it is no whole path or has no name.
pub(crate) fn name_and_place(folder: &Path) -> Option<(String, String)> {
    let (name, place) = (folder.file_name()?, folder.parent()?);
    Some((name.to_string_lossy().into_owned(), place.display().to_string()))
}

impl Form {
    /// The folder it will have.
    pub(crate) fn folder(&self) -> PathBuf {
        let is_it = |folder: &&PathBuf| folder.parent() == Some(self.parent.as_path()) && folder.file_name() == Some(self.name.as_ref());
        if let Some(existing) = self.existing.as_ref().filter(is_it) {
            return existing.clone();
        }
        self.parent.join(folder_name(&self.name))
    }

    /// Whether it has a name that a folder can have.
    pub(crate) fn has_name(&self) -> bool {
        self.folder() != self.parent
    }

    /// What Git is asked for. `owner` stands in a licence that names one, and `year` with it.
    pub(crate) fn request(&self, owner: &str, year: u64) -> NewLocalRepository {
        let mut files = Vec::new();
        let mut file = |name: &str, text: String| {
            if let Ok(path) = RepoPath::new(name) {
                files.push((path, text.into_bytes()));
            }
        };
        if self.has_readme {
            let about = self.description.trim();
            let about = if about.is_empty() { String::new() } else { format!("\n{about}\n") };
            file("README.md", format!("# {}\n{about}", self.name.trim()));
        }
        // Git for Windows turns line ends around on its own, and a service does not.
        file(".gitattributes", "# Line ends are LF in the repository, whatever a computer uses.\n* text=auto\n".into());
        if let Some((_, text)) = IGNORES.get(self.ignore).filter(|(_, text)| !text.is_empty()) {
            file(".gitignore", (*text).to_owned());
        }
        if let Some((_, text)) = LICENCES.get(self.licence).filter(|(_, text)| !text.is_empty()) {
            file("LICENSE", text.replace("{year}", &year.to_string()).replace("{name}", owner));
        }
        let commit = CommitText { summary: "Initial commit".into(), ..CommitText::default() };
        NewLocalRepository { folder: self.folder(), branch: None, files, commit: Some(commit) }
    }
}

/// The year of a time, in UTC.
pub(crate) fn year(time: std::time::SystemTime) -> u64 {
    let days = time.duration_since(std::time::UNIX_EPOCH).map_or(0, |time| time.as_secs() / 86_400);
    // The years of 400 have 146 097 days, and days are counted from a March on, so that the leap day is the last of a year (Howard Hinnant,
    // "chrono-Compatible Low-Level Date Algorithms", `civil_from_days`).
    let shifted = days + 719_468;
    let day = shifted % 146_097;
    let year = (day - day / 1_460 + day / 36_524 - day / 146_096) / 365;
    let day_of_year = day - (365 * year + year / 4 - year / 100);
    shifted / 146_097 * 400 + year + u64::from(day_of_year >= 306)
}

/// What a clone does at the moment: "Getting it, 45 %, 12 MB".
pub(crate) fn words(progress: &Progress) -> String {
    let stage = match progress.stage {
        Stage::Counting | Stage::Compressing => "The server prepares it",
        Stage::Receiving => "Getting it",
        Stage::Resolving => "Putting it together",
        Stage::CheckingOut => "Writing the files",
        Stage::LargeFiles => "Getting large files",
        _ => "Working",
    };
    let part = progress.count.filter(|(_, all)| *all > 0).map(|(done, all)| format!(", {} %", done.min(all) * 100 / all));
    let bytes = progress.bytes.map(|bytes| match bytes {
        0..1_000_000 => format!(", {} kB", bytes / 1_000),
        1_000_000..1_000_000_000 => format!(", {} MB", bytes / 1_000_000),
        _ => format!(", {}.{} GB", bytes / 1_000_000_000, bytes / 100_000_000 % 10),
    });
    format!("{stage}{}{}", part.unwrap_or_default(), bytes.unwrap_or_default())
}

/// A repository at a service, in the list to clone from.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Remote {
    pub(crate) owner: String,
    pub(crate) name: String,
    pub(crate) about: String,
    pub(crate) address: String,
    pub(crate) is_private: bool,
    pub(crate) is_fork: bool,
    pub(crate) is_archived: bool,
}

impl rows::Row for Remote {
    type Key = String;

    fn key(&self) -> String {
        self.address.clone()
    }
}

impl From<RemoteRepository> for Remote {
    fn from(repository: RemoteRepository) -> Self {
        let owner = repository.owner.strip_suffix(&format!("/{}", repository.name)).unwrap_or(&repository.owner);
        Self {
            owner: shown::line(owner),
            address: repository.https.to_string(),
            is_private: repository.visibility != Visibility::Public,
            is_fork: repository.parent.is_some(),
            is_archived: repository.archived,
            name: shown::line(&repository.name),
            about: shown::line(&repository.description),
        }
    }
}

impl Remote {
    /// What a screen reader says of it.
    pub(crate) fn spoken(&self) -> String {
        let marks = [(self.is_private, "private"), (self.is_fork, "a fork"), (self.is_archived, "archived")];
        let marks = marks.iter().filter(|(is_so, _)| *is_so).map(|(_, word)| *word);
        let about = Some(self.about.as_str()).filter(|about| !about.is_empty());
        std::iter::once(self.name.as_str()).chain(marks).chain(about).collect::<Vec<_>>().join(", ")
    }
}

/// Those with `text` in their name or owner, by owner and name. One that came with two pages stands there once.
pub(crate) fn shown(all: &[Remote], text: &str) -> Vec<Remote> {
    let text = text.trim().to_lowercase();
    let is_wanted = |remote: &&Remote| text.is_empty() || format!("{}/{}", remote.owner, remote.name).to_lowercase().contains(&text);
    let mut rows: Vec<_> = all.iter().filter(is_wanted).cloned().collect();
    rows.sort_by_cached_key(|remote| {
        (remote.owner.to_lowercase(), remote.owner.clone(), remote.name.to_lowercase(), remote.address.clone())
    });
    rows.dedup_by(|one, other| one.address == other.address);
    rows
}

/// The folder a clone of this address goes into, below `parent`.
pub(crate) fn clone_folder(address: &RemoteAddress, parent: &Path) -> Option<PathBuf> {
    address.folder_name().map(|name| parent.join(name))
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, UNIX_EPOCH};

    use super::*;

    #[test]
    fn a_folder_is_whole_or_begins_at_home() {
        let home = std::env::temp_dir();
        let folder = |typed: &str| folder_from(typed, Some(home.clone()));
        assert_eq!((folder(" ~ "), folder("~/Git/lamp")), (Ok(home.clone()), Ok(home.join("Git/lamp"))));
        assert_eq!(folder(&home.display().to_string()), Ok(home.clone()));
        for bad in ["", "Git/lamp", "~mara/lamp", "../lamp"] {
            assert!(folder(bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn a_name_becomes_a_folder_that_every_system_takes() {
        for (name, folder) in
            [(" Long bow ", "Long-bow"), ("a/../b", "a-..-b"), ("Kürek", "Kürek"), ("..", ""), ("a: *b", "a-b"), ("v1.", "v1")]
        {
            assert_eq!(folder_name(name), folder, "{name}");
        }
    }

    #[test]
    fn an_address_can_be_short() {
        assert_eq!(address("harbour/lamp").unwrap().to_git(), "https://github.com/harbour/lamp");
        assert_eq!(address(" https://git.example/a/b/c.git ").unwrap().to_git(), "https://git.example/a/b/c.git");
        for bad in ["", "ext::sh -c touch", "--upload-pack=touch"] {
            let error = address(bad).unwrap_err();
            assert!(error.ends_with('.') && error.starts_with(char::is_uppercase), "{bad}: {error}");
        }
    }

    #[test]
    fn a_folder_that_is_there_keeps_its_name() {
        let existing = std::env::temp_dir().join("Long bow (old)");
        let (name, parent) = name_and_place(&existing).unwrap();
        let form = Form { name, parent: parent.into(), existing: Some(existing.clone()), ..Form::default() };
        assert_eq!(form.folder(), existing);
        // Another name or another place is a new folder.
        assert_eq!(Form { name: "Long bow".into(), ..form.clone() }.folder(), std::env::temp_dir().join("Long-bow"));
        assert_eq!(Form { parent: existing.clone(), ..form }.folder(), existing.join("Long-bow-old-"));
    }

    #[test]
    fn a_new_repository_begins_with_what_was_chosen() {
        let names = |form: &Form| form.request("Mara", 2027).files.iter().map(|(path, _)| path.to_string()).collect::<Vec<_>>();
        let form = Form { name: "Long bow".into(), parent: "/boats".into(), ..Form::default() };
        assert_eq!((form.folder(), names(&form)), (PathBuf::from("/boats/Long-bow"), vec![".gitattributes".to_owned()]));
        let form = Form { has_readme: true, description: "A boat.".into(), ignore: 7, licence: 1, ..form };
        assert_eq!(names(&form), ["README.md", ".gitattributes", ".gitignore", "LICENSE"]);
        let files = form.request("Mara", 2027).files;
        assert_eq!(files[0].1, b"# Long bow\n\nA boat.\n");
        let licence = String::from_utf8(files[3].1.clone()).unwrap();
        assert!(licence.contains("Copyright (c) 2027 Mara\n") && !licence.contains('{'));
    }

    #[test]
    fn no_choice_is_empty_but_the_first() {
        for (name, text) in IGNORES.iter().chain(&LICENCES) {
            assert_eq!(text.is_empty(), *name == "None", "{name}");
        }
    }

    #[test]
    fn a_year_changes_at_its_end() {
        let at = |seconds| year(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!([at(0), at(946_684_799), at(946_684_800)], [1970, 1999, 2000]);
        assert_eq!([at(1_709_164_800), at(1_798_761_599), at(1_798_761_600)], [2024, 2026, 2027]);
    }

    #[test]
    fn progress_is_said_as_far_as_it_is_known() {
        let progress = |stage, count, bytes| words(&Progress { stage, count, bytes });
        assert_eq!(progress(Stage::Receiving, Some((45, 100)), Some(12_400_000)), "Getting it, 45 %, 12 MB");
        assert_eq!(progress(Stage::Resolving, None, None), "Putting it together");
        assert_eq!(progress(Stage::Receiving, Some((0, 0)), Some(2_340_000_000)), "Getting it, 2.3 GB");
    }

    #[test]
    fn a_list_is_by_owner_and_has_each_once() {
        let remote = |owner: &str, name: &str| Remote {
            owner: owner.into(),
            name: name.into(),
            about: String::new(),
            address: format!("https://git.example/{owner}/{name}"),
            is_private: name == "lamp",
            is_fork: false,
            is_archived: false,
        };
        let all = [remote("mara", "oar"), remote("harbour", "Lamp"), remote("harbour", "buoy"), remote("mara", "oar")];
        let names = |text: &str| shown(&all, text).iter().map(|remote| remote.name.clone()).collect::<Vec<_>>();
        assert_eq!(names(""), ["buoy", "Lamp", "oar"]);
        assert_eq!((names("HARBOUR/l"), names("x")), (vec!["Lamp".to_owned()], vec![]));
        assert_eq!(remote("mara", "lamp").spoken(), "lamp, private");
    }
}
