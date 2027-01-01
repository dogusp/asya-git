//! What the crate reads and writes, against the real `git`: the diffs it makes are read, and the patches of chosen lines are applied by it.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing unwrap is a failing test")]

use std::{
    fs,
    io::Write as _,
    path::Path,
    process::{Command, Stdio},
};

use asya_for_git_diff::{Limits, PatchError, discard_patch, parse, stage_patch};
use asya_for_git_model::{ChangeKind, Chosen, DiffContent, FileDiff, LineKind};
use tempfile::TempDir;

struct Repository {
    folder: TempDir,
}

impl Repository {
    fn new() -> Self {
        let repository = Self { folder: TempDir::new().unwrap() };
        repository.git(&["init", "--quiet"]);
        repository
    }

    fn path(&self) -> &Path {
        self.folder.path()
    }

    fn command(&self, arguments: &[&str]) -> Command {
        let mut command = Command::new("git");
        for (name, _) in std::env::vars_os().filter(|(name, _)| name.to_string_lossy().starts_with("GIT_")) {
            command.env_remove(name);
        }
        command
            .current_dir(self.path())
            .env("GIT_CONFIG_GLOBAL", self.path().join(".git/no-such-file"))
            .env("GIT_CONFIG_NOSYSTEM", "1")
            .env("GIT_ATTR_NOSYSTEM", "1")
            .env("XDG_CONFIG_HOME", self.path().join(".git/no-such-folder"))
            .env("GIT_CEILING_DIRECTORIES", self.path())
            .env("LC_ALL", "C")
            .args([
                "-c",
                "user.name=Test",
                "-c",
                "user.email=test@example.invalid",
                "-c",
                "core.autocrlf=false",
                "-c",
                "commit.gpgSign=false",
            ])
            .args(arguments);
        command
    }

    fn git(&self, arguments: &[&str]) -> Vec<u8> {
        let output = self.command(arguments).output().unwrap();
        assert!(output.status.success(), "git {arguments:?}: {}", String::from_utf8_lossy(&output.stderr));
        output.stdout
    }

    fn apply(&self, arguments: &[&str], patch: &[u8]) {
        let mut child = self
            .command(&["apply", "--whitespace=nowarn"])
            .args(arguments)
            .arg("-")
            .stdin(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        child.stdin.take().unwrap().write_all(patch).unwrap();
        let output = child.wait_with_output().unwrap();
        assert!(output.status.success(), "{}\n{}", String::from_utf8_lossy(&output.stderr), String::from_utf8_lossy(patch));
    }

    fn write(&self, name: &str, content: impl AsRef<[u8]>) {
        fs::write(self.path().join(name), content).unwrap();
    }

    fn read(&self, name: &str) -> Vec<u8> {
        fs::read(self.path().join(name)).unwrap()
    }

    fn commit_all(&self) {
        self.git(&["add", "--all"]);
        self.git(&["commit", "--quiet", "--message=x"]);
    }

    fn diff(&self, arguments: &[&str]) -> Vec<FileDiff> {
        let fixed = [
            "diff",
            "--patch",
            "--unified=3",
            "--full-index",
            "--no-color",
            "--no-ext-diff",
            "--no-textconv",
            "--submodule=short",
            "--src-prefix=a/",
            "--dst-prefix=b/",
        ];
        parse(&self.git(&[&fixed[..], arguments].concat()), &Limits::default()).unwrap()
    }

    fn index(&self, name: &str) -> Vec<u8> {
        self.git(&["show", &format!(":{name}")])
    }
}

/// The changed lines with these numbers, counted through the diff.
fn lines(file: &FileDiff, wanted: &[usize]) -> Chosen {
    let DiffContent::Text { hunks, .. } = &file.content else { panic!("no text") };
    let mut count = 0;
    let mut chosen = Vec::new();
    for hunk in hunks {
        let mut places = Vec::new();
        for (place, _) in hunk.lines.iter().enumerate().filter(|(_, line)| line.kind != LineKind::Context) {
            if wanted.contains(&count) {
                places.push(place);
            }
            count += 1;
        }
        chosen.push(places);
    }
    Chosen::Lines(chosen)
}

/// Commits the old text, writes the new one, stages and then discards the chosen lines, and says what is in the index and in the file.
fn round(old: &str, new: &str, wanted: &[usize]) -> (String, String) {
    let repository = Repository::new();
    repository.write("n", old);
    repository.commit_all();
    repository.write("n", new);
    let file = repository.diff(&[]).remove(0);
    let chosen = lines(&file, wanted);
    repository.apply(&["--cached"], &stage_patch(&file, &chosen).unwrap().unwrap());
    let staged = repository.index("n");
    assert_eq!(repository.read("n"), new.as_bytes(), "staging does not touch the file");
    repository.apply(&[], &discard_patch(&file, &chosen).unwrap().unwrap());
    (String::from_utf8(staged).unwrap(), String::from_utf8(repository.read("n")).unwrap())
}

#[test]
fn chosen_lines_of_several_hunks() {
    let old: String = (1..=30).fold(String::new(), |text, line| text + &format!("{line}\n"));
    let new = old.replace("\n3\n", "\nx\ny\n").replace("\n15\n", "\n").replace("\n28\n", "\n28\nz\n");
    // -3 +x +y, -15, +z
    let (staged, left) = round(&old, &new, &[2, 4]);
    assert_eq!(staged, old.replace("\n3\n", "\n3\ny\n").replace("\n28\n", "\n28\nz\n"));
    assert_eq!(left, old.replace("\n3\n", "\nx\n").replace("\n15\n", "\n"));
}

#[test]
fn ends_of_lines_and_of_files() {
    assert_eq!(round("a\nc", "a\nC", &[1]), ("a\nc\nC".into(), "a\n".into()));
    assert_eq!(round("a\nc", "a\nC", &[0]), ("a\n".into(), "a\nc\nC".into()));
    assert_eq!(round("a\nc", "a\nc\n", &[0, 1]), ("a\nc\n".into(), "a\nc".into()));
    assert_eq!(round("a\r\nb\r\nc\r\n", "a\r\nB\r\nc\r\nd", &[2]), ("a\r\nb\r\nc\r\nd".into(), "a\r\nB\r\nc\r\n".into()));
    assert_eq!(round("a\r\nb\r\n", "a\nb\n", &[0, 2]), ("b\r\na\n".into(), "a\r\nb\n".into()));
}

#[test]
fn a_new_file_by_lines() {
    let repository = Repository::new();
    repository.write("other", "x\n");
    repository.commit_all();
    repository.write("s p\u{fc}", "a\nb\nc\n");
    repository.git(&["add", "--intent-to-add", "--all"]);
    let file = repository.diff(&[]).remove(0);
    assert_eq!((file.kind, file.path.as_bytes()), (ChangeKind::Added, "s p\u{fc}".as_bytes()));
    repository.git(&["reset", "--quiet"]);
    repository.apply(&["--cached"], &stage_patch(&file, &lines(&file, &[0, 2])).unwrap().unwrap());
    assert_eq!(repository.index("s p\u{fc}"), b"a\nc\n");
    repository.apply(&[], &discard_patch(&file, &lines(&file, &[0])).unwrap().unwrap());
    assert_eq!(repository.read("s p\u{fc}"), b"b\nc\n");
}

#[test]
fn a_deleted_file_by_lines() {
    let repository = Repository::new();
    repository.write("n", "a\nb\nc\n");
    repository.commit_all();
    fs::remove_file(repository.path().join("n")).unwrap();
    let file = repository.diff(&[]).remove(0);
    repository.apply(&["--cached"], &stage_patch(&file, &lines(&file, &[1])).unwrap().unwrap());
    assert_eq!(repository.index("n"), b"a\nc\n");
    repository.apply(&[], &discard_patch(&file, &lines(&file, &[1])).unwrap().unwrap());
    assert_eq!(repository.read("n"), b"b\n");
}

#[test]
fn a_renamed_file_by_lines() {
    let repository = Repository::new();
    let old: String = (1..=20).fold(String::new(), |text, line| text + &format!("{line}\n"));
    repository.write("o ld", &old);
    repository.commit_all();
    fs::rename(repository.path().join("o ld"), repository.path().join("new")).unwrap();
    let new = old.replace("\n5\n", "\nfive\n").replace("\n15\n", "\nfifteen\n");
    repository.write("new", &new);
    repository.git(&["add", "--all"]);
    let file = repository.diff(&["--cached", "--find-renames"]).remove(0);
    assert_eq!((file.kind, file.from.as_ref().unwrap().as_bytes()), (ChangeKind::Renamed, &b"o ld"[..]));
    repository.git(&["reset", "--quiet"]);
    repository.apply(&["--cached"], &stage_patch(&file, &lines(&file, &[0, 1])).unwrap().unwrap());
    assert_eq!(repository.index("new"), old.replace("\n5\n", "\nfive\n").as_bytes());
    assert_eq!(repository.git(&["ls-files"]), b"new\n");
    repository.apply(&[], &discard_patch(&file, &lines(&file, &[0, 1])).unwrap().unwrap());
    assert_eq!(repository.read("new"), old.replace("\n15\n", "\nfifteen\n").as_bytes());
    // All of it goes back to the old name.
    repository.write("new", &new);
    repository.apply(&[], &discard_patch(&file, &Chosen::All).unwrap().unwrap());
    assert_eq!(repository.read("o ld"), old.as_bytes());
    assert!(!repository.path().join("new").exists());
}

#[test]
fn empty_files() {
    let repository = Repository::new();
    repository.write("gone", "");
    repository.commit_all();
    fs::remove_file(repository.path().join("gone")).unwrap();
    repository.write("new", "");
    repository.git(&["add", "--all"]);
    let files = repository.diff(&["--cached", "--no-renames"]);
    repository.git(&["reset", "--quiet"]);
    for file in &files {
        repository.apply(&["--cached"], &stage_patch(file, &Chosen::All).unwrap().unwrap());
    }
    assert_eq!(repository.git(&["ls-files"]), b"new\n");
    for file in &files {
        repository.apply(&[], &discard_patch(file, &Chosen::All).unwrap().unwrap());
    }
    assert!(repository.path().join("gone").exists() && !repository.path().join("new").exists());
}

#[cfg(unix)]
#[test]
fn modes_and_types() {
    use std::os::unix::fs::{PermissionsExt as _, symlink};
    let repository = Repository::new();
    repository.write("mode", "a\n");
    repository.write("type", "a\n");
    repository.commit_all();
    repository.write("mode", "a\nb\n");
    fs::set_permissions(repository.path().join("mode"), fs::Permissions::from_mode(0o755)).unwrap();
    fs::remove_file(repository.path().join("type")).unwrap();
    symlink("mode", repository.path().join("type")).unwrap();
    let files = repository.diff(&[]);
    let kinds: Vec<_> = files.iter().map(|file| (file.kind, file.modes)).collect();
    assert_eq!(
        kinds,
        [
            (ChangeKind::Modified, (Some(0o100_644), Some(0o100_755))),
            (ChangeKind::TypeChanged, (Some(0o100_644), None)),
            (ChangeKind::TypeChanged, (None, Some(0o120_000))),
        ]
    );
    repository.apply(&["--cached"], &stage_patch(&files[0], &lines(&files[0], &[0])).unwrap().unwrap());
    let both = [stage_patch(&files[1], &Chosen::All).unwrap().unwrap(), stage_patch(&files[2], &Chosen::All).unwrap().unwrap()].concat();
    repository.apply(&["--cached"], &both);
    let staged = String::from_utf8(repository.git(&["ls-files", "--stage"])).unwrap();
    assert!(staged.contains("100755 ") && staged.contains("120000 "), "{staged}");
    assert!(repository.diff(&[]).is_empty(), "all of it is staged");
    let back =
        [discard_patch(&files[2], &Chosen::All).unwrap().unwrap(), discard_patch(&files[1], &Chosen::All).unwrap().unwrap()].concat();
    repository.apply(&[], &back);
    assert_eq!(repository.read("type"), b"a\n");
    assert!(!fs::symlink_metadata(repository.path().join("type")).unwrap().file_type().is_symlink());
    // By lines the mode stays, as a whole it goes back.
    repository.apply(&[], &discard_patch(&files[0], &Chosen::All).unwrap().unwrap());
    assert_eq!(fs::metadata(repository.path().join("mode")).unwrap().permissions().mode() & 0o111, 0);
}

#[cfg(unix)]
#[test]
fn a_link_is_never_taken_apart() {
    use std::os::unix::fs::symlink;
    let repository = Repository::new();
    let link = repository.path().join("link");
    symlink("old", &link).unwrap();
    repository.commit_all();
    fs::remove_file(&link).unwrap();
    symlink("new", &link).unwrap();
    let file = repository.diff(&[]).remove(0);
    assert_eq!((file.kind, file.modes), (ChangeKind::Modified, (Some(0o120_000), Some(0o120_000))));
    for line in [0, 1] {
        assert_eq!(stage_patch(&file, &lines(&file, &[line])), Err(PatchError::WholeOnly));
        assert_eq!(discard_patch(&file, &lines(&file, &[line])), Err(PatchError::WholeOnly));
    }
    repository.apply(&["--cached"], &stage_patch(&file, &Chosen::All).unwrap().unwrap());
    assert_eq!(repository.index("link"), b"new");
    assert!(repository.git(&["ls-files", "--stage"]).starts_with(b"120000 "));
    repository.apply(&[], &discard_patch(&file, &Chosen::All).unwrap().unwrap());
    assert_eq!(fs::read_link(&link).unwrap(), Path::new("old"));
}

#[test]
fn a_diff_without_context_is_refused() {
    let repository = Repository::new();
    let old = "a\nb\n".repeat(5);
    repository.write("n", &old);
    repository.commit_all();
    repository.write("n", format!("{old}new\n").replacen("a\nb\n", "a\nb\nx\n", 1));
    repository.git(&["config", "diff.context", "0"]);
    // The options the crate asks for win over the configuration.
    let good = repository.diff(&[]).remove(0);
    assert!(stage_patch(&good, &Chosen::All).unwrap().is_some());
    let bare = parse(&repository.git(&["diff", "--full-index"]), &Limits::default()).unwrap().remove(0);
    assert_eq!(stage_patch(&bare, &lines(&bare, &[0])), Err(PatchError::NoContext));
    assert_eq!(discard_patch(&bare, &Chosen::All), Err(PatchError::NoContext));
}

#[test]
fn a_conflict_and_its_merge_are_read() {
    let repository = Repository::new();
    repository.write("n", "a\nb\nc\n");
    repository.write("bin", b"a\0");
    repository.commit_all();
    let first = String::from_utf8(repository.git(&["rev-parse", "HEAD"])).unwrap();
    repository.write("n", "a\nb\nours\n");
    repository.write("bin", b"b\0");
    repository.commit_all();
    let ours = String::from_utf8(repository.git(&["rev-parse", "HEAD"])).unwrap();
    repository.git(&["checkout", "--quiet", first.trim()]);
    repository.write("n", "a\nb\ntheirs\n");
    repository.write("bin", b"c\0");
    repository.commit_all();
    assert!(!repository.command(&["merge", ours.trim()]).output().unwrap().status.success());
    let files = repository.diff(&[]);
    assert_eq!(files.len(), 2);
    assert!(files.iter().all(|file| file.kind == ChangeKind::Conflicted), "{files:?}");
    assert_eq!(files[0].content, DiffContent::Binary { old: None, new: None });
    let DiffContent::Text { hunks, .. } = &files[1].content else { panic!("no text") };
    assert!(hunks[0].lines.iter().any(|line| line.kind == LineKind::Added && line.bytes == b"ours"));
    assert!(hunks[0].lines.iter().any(|line| line.kind == LineKind::Context && line.bytes == b"theirs"));
    assert!(repository.diff(&["--cached"]).iter().all(|file| file.kind == ChangeKind::Conflicted));

    repository.write("n", "a\nb\nboth\n");
    repository.commit_all();
    let merge = parse(&repository.git(&["show", "--format=", "--full-index", "HEAD"]), &Limits::default()).unwrap();
    assert!(merge.iter().all(|file| file.kind == ChangeKind::Modified), "{merge:?}");
}

#[test]
fn a_submodule_is_read() {
    let repository = Repository::new();
    repository.write("n", "a\n");
    repository.commit_all();
    let id = String::from_utf8(repository.git(&["rev-parse", "HEAD"])).unwrap();
    repository.git(&["update-index", "--add", "--cacheinfo", &format!("160000,{},s", id.trim())]);
    let file = repository.diff(&["--cached"]).remove(0);
    let DiffContent::Submodule { old: None, new: Some(new) } = file.content else { panic!("{file:?}") };
    assert_eq!(new.as_str(), id.trim());
}

#[test]
fn names_nobody_expects() {
    let repository = Repository::new();
    // Windows has no such names, and macOS takes only UTF-8, so the index alone holds them.
    let empty = String::from_utf8(repository.git(&["hash-object", "-w", "--stdin"])).unwrap();
    let names = ["a b/x b/a b/x", "tab\there", "line\nend", "quote\"back\\slash", "\u{202e}gpj", "-- a"];
    for name in &names {
        repository.git(&[
            "-c",
            "core.protectNTFS=false",
            "update-index",
            "--add",
            "--cacheinfo",
            &format!("100644,{},{name}", empty.trim()),
        ]);
    }
    let files = repository.diff(&["--cached"]);
    let mut read: Vec<_> = files.iter().map(|file| file.path.as_bytes().to_vec()).collect();
    let mut expected: Vec<_> = names.iter().map(|name| name.as_bytes().to_vec()).collect();
    read.sort();
    expected.sort();
    assert_eq!(read, expected);
}
