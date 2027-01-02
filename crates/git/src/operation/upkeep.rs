//! Small things around a repository: `.gitignore`, settings, submodules, Git LFS, and locks that were left.

use std::{
    ffi::OsStr,
    fs,
    io::Write as _,
    path::{Path, PathBuf},
    time::SystemTime,
};

use asya_for_git_model::{Failure, FailureKind, ObjectId, RepoPath};

use super::{Control, Course};
use crate::{
    ConfigKey, Git, Programs, Repository, Starts, bytes,
    failure::of_system,
    run::{Command, Raw, Words},
};

/// The submodules that [`Repository::settled_submodules`] found at their commits.
#[derive(Debug, Clone, Default)]
pub struct SettledSubmodules(Vec<(RepoPath, ObjectId)>);

impl SettledSubmodules {
    /// Whether there are none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What Git is to pass over.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Ignored {
    /// This file.
    File(RepoPath),
    /// This folder with all in it.
    Folder(RepoPath),
    /// All files with this ending, written without its dot.
    Ending(String),
}

/// A lock that another program left, or still holds.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LockFile {
    /// The file.
    pub path: PathBuf,
    /// When it was written. A fresh one is mostly held by somebody who works.
    pub written: SystemTime,
    size: u64,
}

impl Repository {
    /// Adds lines to the `.gitignore` at the root. What Git knows already stays known to it.
    ///
    /// # Errors
    /// `AccessDenied` if it can't be written or is a link.
    pub async fn ignore(&self, what: &[Ignored], control: &Control) -> Result<(), Failure> {
        let _course = Course::begin(self, control).await?;
        let root = self.layout().root.clone().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let file = root.join(".gitignore");
        let old = match file.symlink_metadata() {
            // It could lead anywhere, and what is there is not of this repository.
            Ok(found) if !found.is_file() => return Err(Failure::new(FailureKind::AccessDenied(file))),
            Ok(_) => fs::read(&file).map_err(|error| of_system(&file, &error))?,
            Err(_) => Vec::new(),
        };
        let lines: Vec<_> = what
            .iter()
            .map(pattern)
            .collect::<Option<_>>()
            .ok_or_else(|| Failure::with_details(FailureKind::Unknown, "A name with a line break can't stand in a .gitignore."))?;
        let added = added(&old, &lines);
        // Only the end is written, so nothing that stands there can get lost.
        let write = || fs::File::options().append(true).create(true).open(&file)?.write_all(&added);
        write().map_err(|error| of_system(&file, &error))
    }

    /// Sets a setting of this repository, or takes it out.
    ///
    /// # Errors
    /// If git does not take the value or another program holds the lock.
    pub async fn set_setting(&self, key: &ConfigKey, value: Option<&str>, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        set(course.changing("config").option("--local"), key, value).await
    }

    /// Brings the submodules to the commits this repository names, and fetches those that are not here yet. One with changes in the way is left as it is.
    ///
    /// # Errors
    /// If one has commits that are on no branch, as nobody would find them again, and those of fetching.
    pub async fn update_submodules(&self, control: &Control) -> Result<(), Failure> {
        // The commit that is named here is never lost, on a branch or not.
        const LOSES: &str =
            r#"test "$(git rev-parse HEAD)" = "$sha1" || test -n "$(git for-each-ref --count=1 --contains HEAD)" || echo "$displaypath""#;
        let course = Course::begin(self, control).await?;
        let losing = course.command("submodule").options(&["--quiet", "foreach", "--recursive", LOSES]).done().await?;
        if !losing.stdout.is_empty() {
            let names = bytes::text(&losing.stdout).lines().collect::<Vec<_>>().join(", ");
            let words = format!("There are commits on no branch in {names}. Make a branch for them there first.");
            return Err(Failure::with_details(FailureKind::Unknown, words));
        }
        let command = control.asks(course.command("submodule")).options(&["update", "--init", "--recursive", "--progress"]);
        command.reaches(control.folders).done().await?;
        Ok(())
    }

    /// The submodules that stand at the commit this repository names for them: the user has not taken them anywhere else.
    ///
    /// # Errors
    /// If git can't be asked.
    pub async fn settled_submodules(&self) -> Result<SettledSubmodules, Failure> {
        let mut settled = Vec::new();
        if self.layout().root.as_ref().is_none_or(|root| !root.join(".gitmodules").is_file()) {
            return Ok(SettledSubmodules(settled));
        }
        let parts = self.checked_out_submodules().await?;
        let committed =
            if parts.is_empty() { Vec::new() } else { self.submodules_in("ls-tree", &["-r", "-z", "--full-tree", "HEAD"]).await? };
        let staged =
            if committed.is_empty() { Vec::new() } else { self.submodules_in("ls-files", &["--stage", "-z", "--full-name"]).await? };
        for (path, folder) in parts {
            let named = |all: &[(RepoPath, ObjectId)]| all.iter().find(|(own, _)| *own == path).map(|(_, id)| id.clone());
            let Some(id) = named(&committed).filter(|id| named(&staged).as_ref() == Some(id)) else { continue };
            let at = self.command_in(folder, "rev-parse").options(&["--verify", "--quiet", "HEAD"]).done_with(&[0, 1]).await?;
            if bytes::id(bytes::one_answer(&at.stdout)).as_ref() == Some(&id) {
                settled.push((path, id));
            }
        }
        Ok(SettledSubmodules(settled))
    }

    /// Takes those along to the commits that are named now, after something else was checked out. Nothing is fetched. Gives those that stay where they are, with
    /// the reason: a commit that is not here, or changes in the way.
    ///
    /// # Errors
    /// If git can't be asked.
    pub async fn submodules_follow(&self, settled: SettledSubmodules, control: &Control) -> Result<Vec<(RepoPath, Failure)>, Failure> {
        let mut stay = Vec::new();
        if settled.is_empty() {
            return Ok(stay);
        }
        let course = Course::begin(self, control).await?;
        let (named, there) =
            (self.submodules_in("ls-files", &["--stage", "-z", "--full-name"]).await?, self.checked_out_submodules().await?);
        for (path, before) in settled.0 {
            let is_moved = named.iter().any(|(own, id)| *own == path && *id != before);
            if is_moved && there.iter().any(|(own, _)| *own == path) {
                let command = course.changing("submodule").options(&["update", "--checkout", "--no-fetch"]);
                if let Err(failure) = command.path(&path).done().await {
                    stay.push((path, failure));
                }
            }
        }
        Ok(stay)
    }

    /// The submodules in an answer of `ls-tree` or `ls-files --stage`. One in conflict is in none.
    async fn submodules_in(&self, name: &'static str, options: &'static [&'static str]) -> Result<Vec<(RepoPath, ObjectId)>, Failure> {
        // An empty repository has no HEAD.
        let answer = self.command(name).options(options).done_with(&[0, 128]).await?;
        let read = |line: &[u8]| {
            let (told, path) = bytes::split_once(line.strip_prefix(b"160000 ")?, b'\t')?;
            let told = told.strip_prefix(b"commit ").or_else(|| told.strip_suffix(b" 0"))?;
            Some((RepoPath::new(path).ok()?, bytes::id(told)?))
        };
        Ok(answer.stdout.split(|&byte| byte == 0).filter_map(read).collect())
    }

    /// Fetches the large files (Git LFS) of what is checked out.
    ///
    /// # Errors
    /// `LfsMissing` if Git LFS is not installed, and those of fetching.
    pub async fn pull_large_files(&self, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        control.asks(course.command("lfs")).option("pull").reaches(false).done().await?;
        Ok(())
    }

    /// Lets Git LFS keep files from now on: writes it into `.gitattributes` and sets up its hooks here.
    ///
    /// # Errors
    /// `LfsMissing` if Git LFS is not installed.
    pub async fn track_large_files(&self, what: &Ignored, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        // Without the hooks: the next command would refuse to start beside hooks that nobody agreed to. `track` makes them, as the last thing.
        course.changing("lfs").options(&["install", "--local", "--skip-repo"]).done().await?;
        let command = course.changing("lfs").option("track");
        let command = match what {
            Ignored::Ending(ending) => command.value(&Words("--")).value(&Raw(format!("*.{ending}").as_bytes())),
            // A name, not a pattern.
            Ignored::File(path) => command.option("--filename").value(&Words("--")).value(&Raw(path.as_bytes())),
            Ignored::Folder(path) => command.value(&Words("--")).value(&Raw(&[&escaped(path.as_bytes())[..], b"/**"].concat())),
        };
        command.done().await?;
        Ok(())
    }

    /// All that the repository starts after [`track_large_files`](Self::track_large_files), if nothing is new beside the hooks of Git LFS. Whoever wanted Git LFS has agreed to these.
    /// None if there is more, which is a question of its own.
    ///
    /// # Errors
    /// If git or the system refuses to read them.
    pub async fn programs_with_lfs(&self) -> Result<Option<Programs>, Failure> {
        const HOOKS: [&str; 4] = ["post-checkout", "post-commit", "post-merge", "pre-push"];
        let is_hook = |starts: &Starts| matches!(starts, Starts::Hook { file, .. } if file.file_name().and_then(OsStr::to_str).is_some_and(|name| HOOKS.contains(&name)));
        let programs = self.programs().await?;
        Ok(if self.has_agreed_but_for(&programs, is_hook) { Some(programs) } else { None })
    }

    /// Looks at a lock that a failure named. None if it is gone or not one of this repository.
    #[must_use]
    pub fn look_at_lock(&self, path: &Path) -> Option<LockFile> {
        let layout = self.layout();
        let ours = [&layout.git_dir, &layout.common_dir].iter().any(|folder| path.starts_with(folder));
        let plain = path.components().all(|part| !matches!(part, std::path::Component::ParentDir));
        if !ours || !plain || path.extension().is_none_or(|ending| ending != "lock") {
            return None;
        }
        let found = path.symlink_metadata().ok().filter(fs::Metadata::is_file)?;
        Some(LockFile { path: path.to_path_buf(), written: found.modified().ok()?, size: found.len() })
    }

    /// Removes a lock on the user's word. If it is not the one that was looked at, somebody is at work, and it stays.
    ///
    /// # Errors
    /// `ChangedMeanwhile` then, `AccessDenied` if the system refuses.
    pub async fn remove_lock(&self, lock: &LockFile, control: &Control) -> Result<(), Failure> {
        // None of ours is held while it is our turn.
        let _course = Course::begin(self, control).await?;
        if self.look_at_lock(&lock.path).as_ref() != Some(lock) {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        fs::remove_file(&lock.path).map_err(|error| of_system(&lock.path, &error))
    }
}

impl Git {
    /// Sets a setting of the user for all repositories, or takes it out.
    ///
    /// # Errors
    /// If git does not take the value or the file can't be written.
    pub async fn set_global_setting(&self, key: &ConfigKey, value: Option<&str>) -> Result<(), Failure> {
        set(self.command("config").writes().option("--global"), key, value).await
    }
}

async fn set(command: Command, key: &ConfigKey, value: Option<&str>) -> Result<(), Failure> {
    let key = Words(key.as_str());
    match value {
        Some(value) => command.option("--replace-all").value(&key).value(&Words(value)).done().await?,
        // 5: it was not set.
        None => command.option("--unset-all").value(&key).done_with(&[0, 5]).await?,
    };
    Ok(())
}

/// The line for `.gitignore` (gitignore(5)). None if there is none for it.
fn pattern(what: &Ignored) -> Option<Vec<u8>> {
    let line = match what {
        // The slash in front ties it to the root, and what follows is neither a comment nor an exception.
        Ignored::File(path) => [&b"/"[..], &escaped(path.as_bytes())[..]].concat(),
        Ignored::Folder(path) => [&b"/"[..], &escaped(path.as_bytes())[..], b"/"].concat(),
        Ignored::Ending(ending) => [&b"*."[..], &escaped(ending.as_bytes())[..]].concat(),
    };
    (!line.contains(&b'\n')).then_some(line)
}

/// A name that is not taken for a pattern. Spaces at the end would be cut off.
fn escaped(name: &[u8]) -> Vec<u8> {
    let kept = name.iter().rposition(|&byte| byte != b' ').map_or(0, |last| last + 1);
    let mut out = Vec::with_capacity(name.len());
    for (place, &byte) in name.iter().enumerate() {
        if matches!(byte, b'\\' | b'*' | b'?' | b'[') || (byte == b' ' && place >= kept) {
            out.push(b'\\');
        }
        out.push(byte);
    }
    out
}

/// What has to be written at the end of a file so that these lines stand in it, with its own ends of lines.
fn added(old: &[u8], lines: &[Vec<u8>]) -> Vec<u8> {
    let end: &[u8] = if old.windows(2).any(|pair| pair == b"\r\n") { b"\r\n" } else { b"\n" };
    let there: Vec<_> = old.split(|&byte| byte == b'\n').map(|line| line.strip_suffix(b"\r").unwrap_or(line)).collect();
    let new: Vec<_> = lines.iter().filter(|line| !there.contains(&&line[..])).collect();
    let mut out = Vec::new();
    if !new.is_empty() && !old.is_empty() && !old.ends_with(b"\n") {
        out.extend_from_slice(end);
    }
    for line in new {
        out.extend_from_slice(line);
        out.extend_from_slice(end);
    }
    out
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(name: &str) -> Ignored {
        Ignored::File(RepoPath::new(name).unwrap())
    }

    #[test]
    fn names_are_no_patterns() {
        for (what, line) in [
            (file("#a"), Some("/#a")),
            (file("a*[b]?\\ "), Some("/a\\*\\[b]\\?\\\\\\ ")),
            (file("a b"), Some("/a b")),
            (file("a\nb"), None),
            (Ignored::Folder(RepoPath::new("a/b").unwrap()), Some("/a/b/")),
            (Ignored::Ending("log".into()), Some("*.log")),
        ] {
            assert_eq!(pattern(&what).map(|line| String::from_utf8(line).unwrap()).as_deref(), line);
        }
    }

    #[test]
    fn lines_are_added_once() {
        let lines = [b"/a".to_vec(), b"/b".to_vec()];
        assert_eq!(added(b"", &lines), b"/a\n/b\n");
        assert_eq!(added(b"/a", &lines), b"\n/b\n");
        assert_eq!(added(b"/a\r\n", &lines), b"/b\r\n");
        assert_eq!(added(b"/a\n/b\n", &lines), b"");
    }

    proptest! {
        #[test]
        fn what_was_there_stays(old in proptest::collection::vec(any::<u8>(), 0..40), name in "[a-z*# ]{1,8}") {
            let line = pattern(&file(&name)).unwrap();
            let new = [&old[..], &added(&old, std::slice::from_ref(&line))].concat();
            prop_assert!(new.starts_with(&old));
            let is_there = new.split(|&byte| byte == b'\n').any(|found| found.strip_suffix(b"\r").unwrap_or(found) == line);
            prop_assert!(is_there);
        }
    }
}
