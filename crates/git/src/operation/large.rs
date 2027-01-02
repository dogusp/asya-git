//! Giving files to Git LFS (<https://git-lfs.com>), which keeps large ones beside the repository.
//!
//! *Can lose*: nothing. Only the end of `.gitattributes` is written, and files that are committed already are left as they are.
//! *Taken back*: by taking the line out of `.gitattributes`. If a step fails, the ones before it are taken back here.
//! *Cut off*: the line may stand there without the hooks. The same command makes them, and so does the filter of Git LFS itself before it takes the first file.
//!
//! `git lfs track` is not used. It writes through a link, takes a name for one in every folder, can't write one with a line break, and touches every file that is committed
//! already and matches, so that the next commit would convert them all (`commands/command_track.go` of Git LFS 3.7.1).

use std::{
    collections::HashSet,
    fs,
    io::ErrorKind,
    path::{Component, Path, PathBuf},
};

use asya_for_git_model::{Failure, FailureKind, RefName, RemoteName, RepoPath};

use super::{
    Control, Course, Ignored,
    upkeep::{added, append, cut, escaped, own_lines},
};
use crate::{
    Repository,
    bytes::{self, Malformed},
    failure::of_system,
    run::{Command, is_program},
};

const ATTRIBUTES: &str = ".gitattributes";
/// What `git lfs track` writes behind a pattern.
const TO_LFS: &[u8] = b" filter=lfs diff=lfs merge=lfs -text";
/// Git passes over a line that is as long as this (`ATTR_MAX_LINE_LENGTH` in its `attr.h`, since 2.39.1).
const LINE_MAX: usize = 2048;
/// It sends the contents. The others only make files read-only that can be locked.
const SENDS: &str = "pre-push";
/// The `pre-push` that Git LFS writes (`hookBaseContent` in its `lfs/hook.go`, 3.7.1). Older versions write another sentence into it. Such a hook counts as one of the user's.
const OWN_HOOK: &str = concat!(
    "#!/bin/sh\n",
    r#"command -v git-lfs >/dev/null 2>&1 || { printf >&2 "\n%s\n\n" "This repository is configured for Git LFS but 'git-lfs' was not found on your path. "#,
    "If you no longer wish to use Git LFS, remove this hook by deleting the 'pre-push' file in the hooks directory (set by 'core.hookspath'; usually '.git/hooks').",
    r#""; exit 2; }"#,
    "\n",
    r#"git lfs pre-push "$@""#,
    "\n",
);
/// The hooks of Git LFS, in the order in which it makes them (`lfs/hook.go`). It stops at the first that is somebody else's.
const HOOKS: [&str; 4] = [SENDS, "post-checkout", "post-commit", "post-merge"];

/// What Git reads out of its index or a commit too, past every filter: a note in the place of one would be no good to it. The last one are the settings of Git LFS.
const READ_BY_GIT: [&[u8]; 4] = [b".gitattributes", b".gitignore", b".gitmodules", b".lfsconfig"];

/// The hook that sends the contents.
struct Sender {
    /// As Git starts it.
    hook: PathBuf,
    /// Where the call of Git LFS has to stand: the same file, or the one that the hook hands over to.
    file: PathBuf,
    /// The folder of the hooks is the repository's own. Git LFS would also write into any other one: into that of all repositories of the user, or among the files of this one.
    is_inside: bool,
}

/// The `.gitattributes` at the root before something is added.
struct Attributes {
    file: PathBuf,
    on_disk: Option<Vec<u8>>,
    /// Where the disk has none, Git goes by the one in its index (gitattributes(5)), so a new one has to begin with that.
    staged: Vec<u8>,
}

impl Repository {
    /// Lets Git LFS keep these from now on: writes them into the `.gitattributes` at the root and sets Git LFS up here. All of it is done or nothing. `files` are those the user
    /// wants it for; they are kept afterwards, whatever other attributes say, or it fails.
    ///
    /// Gives the other files that Git knows already and that match only now. They are not touched: each goes to Git LFS when it is changed and committed the next time.
    ///
    /// # Errors
    /// `LfsMissing` if Git LFS is not installed, `AccessDenied` if `.gitattributes` or a hook is a link or can't be written, `Conflicts` if it is in conflict, `KeptOutOfLfs` if
    /// another attribute says otherwise of a file, `HookWithoutLfs` if the user has a `pre-push` of their own that does not call Git LFS, `HookIsOff` if it may not run,
    /// `HooksElsewhere` if hooks are looked for outside of the repository's own folder and none there calls it.
    pub async fn track_large_files(&self, what: &[Ignored], files: &[RepoPath], control: &Control) -> Result<Vec<RepoPath>, Failure> {
        let course = Course::begin(self, control).await?;
        let attributes = course.attributes().await?;
        let named = what.iter().filter_map(|what| if let Ignored::File(path) = what { Some(path) } else { None });
        let wanted: Vec<_> = named.chain(files).cloned().collect();
        if let Some(own) = wanted.iter().find(|path| is_read_by_git(path)) {
            return Err(read_by_git(own));
        }
        course.are_files(&wanted).await?;
        let lines: Vec<_> = what.iter().map(line).collect();
        if lines.iter().any(|line| line.len() >= LINE_MAX) {
            return Err(Failure::with_details(FailureKind::Unknown, "Git reads no line of .gitattributes that is as long as this name."));
        }
        let sender = course.sender().await?;
        sender.is_ready()?;
        // `.gitattributes` itself may be new.
        let mut known = self.plain_files().await?;
        let own = RepoPath::new(ATTRIBUTES).map_err(|_| Malformed("the name of a file"))?;
        if !known.contains(&own) {
            known.push(own);
        }
        let before: HashSet<_> = self.given_to_lfs(&known).await?.into_iter().collect();
        let set_up = self.command("config").options(&["--local", "--get-regexp", r"^filter\.lfs\."]).done_with(&[0, 1]).await?;
        course.go_on()?;

        let asked = Asked { lines, wanted, known, before };
        match course.give_to_lfs(&attributes, &asked, &sender).await {
            Ok(given) => Ok(given),
            Err(failure) if set_up.code == Some(0) => Err(failure),
            Err(failure) => Err(course.forget_filter(failure).await),
        }
    }

    /// The ordinary files in the index, without links and submodules, which no filter ever sees.
    async fn plain_files(&self) -> Result<Vec<RepoPath>, Failure> {
        Ok(parse_plain(&self.command("ls-files").options(&["--stage", "-z", "--full-name"]).done().await?.stdout)?)
    }
}

/// What is to be given to Git LFS.
struct Asked {
    lines: Vec<Vec<u8>>,
    /// It fails if one of these is not kept then.
    wanted: Vec<RepoPath>,
    /// The ordinary files in the index, and `.gitattributes`.
    known: Vec<RepoPath>,
    /// Those of them that attributes gave to Git LFS already.
    before: HashSet<RepoPath>,
}

impl Course<'_> {
    /// Git LFS keeps what stands in files. Git reads a link by itself, past every filter, and a folder is none of its files.
    async fn are_files(&self, wanted: &[RepoPath]) -> Result<(), Failure> {
        let root = self.repository.layout().root.clone().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let known = self.indexed(None, wanted).await?;
        for path in wanted {
            let found = bytes::in_folder(&root, path).and_then(|place| place.symlink_metadata().ok());
            let staged = || known.get(path).and_then(|known| known.entry.as_ref()).is_none_or(|(mode, _)| mode & 0o170_000 == 0o100_000);
            if !found.map_or_else(staged, |found| found.is_file()) {
                let details = format!("{path} is a link or a folder, and Git LFS keeps only files.");
                return Err(Failure::with_details(FailureKind::Unknown, details));
            }
        }
        Ok(())
    }

    async fn attributes(&self) -> Result<Attributes, Failure> {
        let root = self.repository.layout().root.clone().ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let file = root.join(ATTRIBUTES);
        let on_disk = own_lines(&file)?;
        let name = RepoPath::new(ATTRIBUTES).map_err(|_| Malformed("the name of a file"))?;
        let known = self.indexed(None, std::slice::from_ref(&name)).await?.remove(&name);
        let staged = match known.map(|known| known.entry) {
            Some(None) => return Err(Failure::new(FailureKind::Conflicts(vec![name]))),
            // A system without links has an ordinary file in its place, with the way to another one in it.
            Some(Some((mode, _))) if mode & 0o170_000 != 0o100_000 => return Err(Failure::new(FailureKind::AccessDenied(file))),
            Some(Some((_, id))) if on_disk.is_none() => self.repository.command("cat-file").option("blob").value(&id).done().await?.stdout,
            None | Some(Some(_)) => Vec::new(),
        };
        Ok(Attributes { file, on_disk, staged })
    }

    /// Where the hook is or will be that sends the contents.
    async fn sender(&self) -> Result<Sender, Failure> {
        let folder = self.repository.command("rev-parse").options(&["--path-format=absolute", "--git-path", "hooks"]).done().await?;
        let folder = bytes::path(bytes::one_answer(&folder.stdout)).ok_or(Malformed("a folder that is not Unicode"))?;
        let hook = folder.join(SENDS);
        let file = handed_over(&hook).unwrap_or_else(|| hook.clone());
        Ok(Sender { is_inside: lies_in(&folder, &self.repository.layout().common_dir), hook, file })
    }

    /// Gives the files that attributes give to Git LFS only now, without those that were asked for. The hooks come last: no other command starts beside hooks that nobody has
    /// agreed to yet.
    async fn give_to_lfs(&self, attributes: &Attributes, asked: &Asked, sender: &Sender) -> Result<Vec<RepoPath>, Failure> {
        self.changing("lfs").options(&["install", "--local", "--skip-repo"]).done().await?;
        let written = attributes.write(&asked.lines)?;
        let given = match self.proven(asked).await {
            Ok(given) => self.make_hooks(sender).await.map(|()| given),
            Err(failure) => Err(failure),
        };
        given.map_err(|failure| attributes.take_back(written.as_deref(), failure))
    }

    /// Takes the settings of Git LFS out of the repository again. There are none if it is not installed.
    async fn forget_filter(&self, failure: Failure) -> Failure {
        let is_there = self.repository.command("config").options(&["--local", "--get-regexp", r"^filter\.lfs\."]).done_with(&[0, 1]).await;
        let gone = match is_there {
            Ok(answer) if answer.code == Some(1) => Ok(()),
            _ => self.changing("config").options(&["--local", "--remove-section", "filter.lfs"]).done().await.map(|_| ()),
        };
        match gone {
            Ok(()) => failure,
            Err(_) => failure.and("The settings filter.lfs could not be taken out of the configuration of this repository again. By themselves they do nothing."),
        }
    }

    /// Asks Git itself what the attributes say now: a later line, a folder's own `.gitattributes` or `.git/info/attributes` counts more than ours.
    async fn proven(&self, asked: &Asked) -> Result<Vec<RepoPath>, Failure> {
        let kept = self.repository.kept_in_lfs(&asked.wanted).await?;
        if let Some(out) = asked.wanted.iter().find(|path| !kept.contains(path)) {
            return Err(Failure::new(FailureKind::KeptOutOfLfs(out.clone())));
        }
        let mut given = self.repository.given_to_lfs(&asked.known).await?;
        // What an older line gave away is not our doing, and is in nobody's way here.
        given.retain(|path| !asked.before.contains(path) && !asked.wanted.contains(path));
        match given.iter().find(|path| is_read_by_git(path)) {
            Some(path) => Err(read_by_git(path)),
            None => Ok(given),
        }
    }

    async fn make_hooks(&self, sender: &Sender) -> Result<(), Failure> {
        // In a folder that is not the repository's own the one that matters is there already.
        if sender.is_inside {
            // 2: one of them is the user's own, and it says how to bring both together.
            self.changing("lfs").option("update").done_with(&[0, 2]).await?;
        }
        // It also ends well where it changed nothing.
        if sender.sends()? { Ok(()) } else { Err(Failure::new(FailureKind::HookWithoutLfs(sender.file.clone()))) }
    }

    /// Sends the contents that these refs need, as the `pre-push` of Git LFS does it, so that the server never gets notes of files that it never saw. Only its own hook is left to do
    /// it, and only if hooks run. What a hook of somebody else does with the line of Git LFS nobody can tell by reading: it can read its input first, end above it or be switched
    /// off by a variable, and the push would go on. If all is there already, this is one question to the server. Nothing happens if Git LFS is not used here.
    pub(super) async fn send_contents(&self, remote: &RemoteName, is_folder: bool, refs: &[RefName], hooks: bool) -> Result<(), Failure> {
        let sender = self.sender().await?;
        if hooks && sender.is_of_lfs() {
            return Ok(());
        }
        // This one is made with the first content.
        let has_contents = self.repository.layout().common_dir.join("lfs/objects").is_dir();
        // A hook that can't be read sends nothing either.
        if !has_contents && !sender.sends().unwrap_or(false) {
            return Ok(());
        }
        self.go_on()?;
        let command = self.control.asks(self.command("lfs")).option("push").reaches(is_folder).value(remote);
        refs.iter().fold(command, Command::value).done().await?;
        Ok(())
    }
}

impl Sender {
    /// Whether Git LFS can make its hooks here, or what sends the contents is there already. Nothing is changed.
    fn is_ready(&self) -> Result<(), Failure> {
        let folder = self.hook.parent().unwrap_or(&self.hook);
        // Git LFS takes a link to nothing or to an empty file for no hook, and would write where it leads.
        for file in HOOKS.iter().map(|name| folder.join(name)).filter(|_| self.is_inside) {
            let is_link = file.symlink_metadata().is_ok_and(|found| found.is_symlink());
            if is_link && !file.metadata().is_ok_and(|found| found.len() > 0) {
                return Err(Failure::new(FailureKind::AccessDenied(file)));
            }
        }
        if self.sends()? || self.is_inside {
            return Ok(());
        }
        Err(Failure::new(if self.file == self.hook {
            FailureKind::HooksElsewhere(folder.to_path_buf())
        } else {
            FailureKind::HookWithoutLfs(self.file.clone())
        }))
    }

    /// Whether the hook is the very one that Git LFS writes, and runs.
    fn is_of_lfs(&self) -> bool {
        is_program(&self.hook) && fs::read(&self.hook).is_ok_and(|text| text == OWN_HOOK.as_bytes())
    }

    /// Whether the hook has the line that sends the contents, for the one who sets up Git LFS. A push does not rely on it. False if there is no hook, or an empty one, which
    /// Git LFS fills.
    ///
    /// # Errors
    /// If there is one that does not send them: it does something else, or Git passes over it because it may not run.
    fn sends(&self) -> Result<bool, Failure> {
        let text = match fs::read(&self.file) {
            Ok(text) => text,
            Err(error) if matches!(error.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(false),
            Err(error) => return Err(of_system(&self.file, &error)),
        };
        let is_empty = text.trim_ascii().is_empty();
        if !is_empty && !calls_lfs(&text) {
            return Err(Failure::new(FailureKind::HookWithoutLfs(self.file.clone())));
        }
        if !is_program(&self.hook) {
            return Err(Failure::new(FailureKind::HookIsOff(self.hook.clone())));
        }
        Ok(!is_empty)
    }
}

impl Attributes {
    /// Adds those lines that don't stand there yet. Gives the whole content if something was written.
    fn write(&self, lines: &[Vec<u8>]) -> Result<Option<Vec<u8>>, Failure> {
        let old = self.on_disk.as_ref().unwrap_or(&self.staged);
        let more = added(old, lines);
        if more.is_empty() {
            return Ok(None);
        }
        let whole = [&old[..], &more].concat();
        append(&self.file, self.length(), if self.on_disk.is_some() { &more } else { &whole })?;
        Ok(Some(whole))
    }

    fn length(&self) -> Option<usize> {
        self.on_disk.as_ref().map(Vec::len)
    }

    /// Takes the lines out again, unless somebody else has written there since.
    fn take_back(&self, written: Option<&[u8]>, failure: Failure) -> Failure {
        let Some(written) = written else { return failure };
        let is_ours = fs::read(&self.file).is_ok_and(|now| now == written);
        if is_ours && cut(&self.file, self.length()).is_ok() {
            return failure;
        }
        failure.and("What was added to .gitattributes could not be taken out again.")
    }
}

fn is_read_by_git(path: &RepoPath) -> bool {
    let name = path.as_bytes().rsplit(|&byte| byte == b'/').next().unwrap_or_default();
    READ_BY_GIT.contains(&name)
}

fn read_by_git(path: &RepoPath) -> Failure {
    Failure::with_details(FailureKind::Unknown, format!("{path} is read by Git itself, so Git LFS can't keep it."))
}

/// Whether a hook hands over to Git LFS: a line that is no remark calls `git lfs pre-push`. The letters alone say nothing: `./selfsign.sh`, `git lfs version` and a sentence for the
/// user have them too. It is one only where a command can begin. Who calls it in another way is told which line is missing; the other mistake would leave contents behind in silence.
fn calls_lfs(hook: &[u8]) -> bool {
    hook.split(|&byte| byte == b'\n').any(|line| {
        let words = line.split(u8::is_ascii_whitespace).filter(|word| !word.is_empty());
        let words: Vec<_> = words.take_while(|word| !word.starts_with(b"#")).collect();
        (0..words.len()).any(|place| is_begin(&words[..place]) && is_call(&words[place..]))
    })
}

/// `git lfs pre-push`, also with the folder of the program.
fn is_call(words: &[&[u8]]) -> bool {
    let is = |word: &[u8], program: &[u8]| {
        let word = word.strip_prefix(b"(").unwrap_or(word);
        word.rsplit(|&byte| byte == b'/').next() == Some(program)
    };
    match words {
        [git, b"lfs", b"pre-push", ..] => is(git, b"git"),
        [lfs, b"pre-push", ..] => is(lfs, b"git-lfs"),
        _ => false,
    }
}

/// Whether the shell takes the next word for a command after these.
fn is_begin(before: &[&[u8]]) -> bool {
    const LEADS: [&[u8]; 11] = [b"!", b"if", b"then", b"else", b"elif", b"while", b"until", b"do", b"exec", b"command", b"time"];
    let Some((last, before)) = before.split_last() else { return true };
    let ends = last.last().is_some_and(|byte| b";&|({".contains(byte));
    // `LANG=C git lfs pre-push`
    let is_variable = last.iter().position(|&byte| byte == b'=').is_some_and(|end| {
        end > 0 && !last[0].is_ascii_digit() && last[..end].iter().all(|&byte| byte == b'_' || byte.is_ascii_alphanumeric())
    });
    ends || ((LEADS.contains(last) || is_variable) && is_begin(before))
}

/// The script that a hook of Husky 9 (<https://typicode.github.io/husky>) hands over to. It puts one line into each of its hooks in `.husky/_`, and that runs the file of the
/// same name in `.husky`. None for every other hook, and if the program between the two is not the one that is known.
fn handed_over(hook: &Path) -> Option<PathBuf> {
    const HANDS_OVER: [&[u8]; 2] = [b". \"$(dirname \"$0\")/h\"", b". \"${0%/*}/h\""];
    const RUNS: &[u8] = b"sh -e \"$s\" \"$@\"";
    let folder = hook.parent()?;
    let around = crate::trust::beside(folder)?;
    let text = fs::read(hook).ok()?;
    let mut lines = text.split(|&byte| byte == b'\n').map(<[u8]>::trim_ascii).filter(|line| !line.is_empty() && !line.starts_with(b"#"));
    let is_wrapper = lines.next().is_some_and(|line| HANDS_OVER.contains(&line)) && lines.next().is_none();
    let runs = is_wrapper && fs::read(folder.join("h")).ok()?.split(|&byte| byte == b'\n').any(|line| line.trim_ascii() == RUNS);
    if runs { Some(around.join(hook.file_name()?)) } else { None }
}

/// Whether a folder, which may not be there yet, really lies in another one, with every link on the way followed.
fn lies_in(folder: &Path, outer: &Path) -> bool {
    for there in folder.ancestors() {
        if there.exists() {
            let rest = folder.strip_prefix(there).unwrap_or(Path::new(""));
            let is_plain = rest.components().all(|part| matches!(part, Component::Normal(_)));
            return is_plain && bytes::real(there).join(rest).starts_with(bytes::real(outer));
        }
        // A link that leads nowhere.
        if there.symlink_metadata().is_ok() {
            return false;
        }
    }
    false
}

/// The line for `.gitattributes` (gitattributes(5)).
fn line(what: &Ignored) -> Vec<u8> {
    let pattern = match what {
        // The slash in front ties it to the root, and what follows is neither a remark nor an exception nor the name of a macro.
        Ignored::File(path) => [&b"/"[..], &escaped(path.as_bytes())].concat(),
        Ignored::Folder(path) => [&b"/"[..], &escaped(path.as_bytes()), b"/**"].concat(),
        Ignored::Ending(ending) => [&b"*."[..], &escaped(ending.as_bytes())].concat(),
    };
    [&quoted(&pattern)[..], TO_LFS].concat()
}

/// A pattern ends at the first space. One with a space, a quotation mark or a control character in it stands in quotation marks, written as in C (`unquote_c_style` in
/// Git's `quote.c`); what makes it a pattern is read after that.
fn quoted(pattern: &[u8]) -> Vec<u8> {
    let is_plain = |byte: &u8| *byte > b' ' && *byte != b'"' && *byte != 0x7f;
    if pattern.iter().all(is_plain) {
        return pattern.to_vec();
    }
    let mut out = vec![b'"'];
    for &byte in pattern {
        match byte {
            b'"' | b'\\' => out.extend([b'\\', byte]),
            0..b' ' | 0x7f => out.extend(format!("\\{byte:03o}").bytes()),
            _ => out.push(byte),
        }
    }
    out.push(b'"');
    out
}

/// `<mode> <id> <stage>\t<path>\0`. One in conflict stands there up to three times.
fn parse_plain(answer: &[u8]) -> Result<Vec<RepoPath>, Malformed> {
    let mut files = Vec::new();
    for entry in bytes::records(answer, 1)? {
        let wrong = || Malformed("a file of the index");
        let (what, path) = bytes::split_once(entry[0], b'\t').ok_or_else(wrong)?;
        let path = RepoPath::new(path).map_err(|_| wrong())?;
        if what.starts_with(b"100") && files.last() != Some(&path) {
            files.push(path);
        }
    }
    Ok(files)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn file(name: &[u8]) -> Ignored {
        Ignored::File(RepoPath::new(name).unwrap())
    }

    /// As Git reads it: the pattern, and what stands behind it.
    fn read(line: &[u8]) -> (Vec<u8>, Vec<u8>) {
        let Some(rest) = line.strip_prefix(b"\"") else {
            let end = line.iter().position(|byte| b" \t\r\n".contains(byte)).unwrap();
            return (line[..end].to_vec(), line[end..].to_vec());
        };
        let (mut out, mut place) = (Vec::new(), 0);
        while rest[place] != b'"' {
            if rest[place] == b'\\' && rest[place + 1].is_ascii_digit() {
                out.push(u8::from_str_radix(std::str::from_utf8(&rest[place + 1..place + 4]).unwrap(), 8).unwrap());
                place += 4;
            } else {
                place += usize::from(rest[place] == b'\\');
                out.push(rest[place]);
                place += 1;
            }
        }
        (out, rest[place + 1..].to_vec())
    }

    #[test]
    fn a_name_is_one_line_about_one_file() {
        let names: [(&[u8], &[u8]); 11] = [
            (b"raft", b"/raft"),
            (b"a b", b"\"/a b\""),
            (b"#a", b"/#a"),
            (b"!a", b"/!a"),
            (b"[attr]x", b"/\\[attr]x"),
            (b"\"a\"", b"\"/\\\"a\\\"\""),
            (b"a*[b]?\\", b"/a\\*\\[b]\\?\\\\"),
            (b"a *", b"\"/a \\\\*\""),
            (b"a\nb filter=x", b"\"/a\\012b filter=x\""),
            (b"a\r", b"\"/a\\015\""),
            (b"\xff", b"/\xff"),
        ];
        for (name, wanted) in names {
            assert_eq!(line(&file(name)), [wanted, TO_LFS].concat(), "{}", String::from_utf8_lossy(name));
        }
        assert_eq!(line(&Ignored::Ending("psd".into())), b"*.psd filter=lfs diff=lfs merge=lfs -text");
        assert_eq!(line(&Ignored::Ending("a b".into())), b"\"*.a b\" filter=lfs diff=lfs merge=lfs -text");
        assert_eq!(line(&Ignored::Folder(RepoPath::new("a b").unwrap())), b"\"/a b/**\" filter=lfs diff=lfs merge=lfs -text");
    }

    #[test]
    fn a_hook_that_calls_git_lfs_is_known() {
        assert!(calls_lfs(b"#!/bin/sh\nmake check\ngit lfs pre-push \"$@\"\n"));
        assert!(calls_lfs(b"  git-lfs pre-push \"$@\""));
        for call in [
            "if git lfs pre-push \"$@\"; then",
            "test -t 0 || /usr/bin/git lfs pre-push \"$@\"",
            "exec git lfs pre-push \"$@\"",
            "(git lfs pre-push \"$@\")",
            "echo one; LANG=C git lfs pre-push \"$@\"",
            "tee log | git-lfs pre-push \"$@\" # sends them",
        ] {
            assert!(calls_lfs(call.as_bytes()), "{call}");
        }
        for other in [
            "",
            "#!/bin/sh\n# no lfs here\nmake check\n",
            "./selfsign.sh",
            "echo \"no lfs\"",
            "git lfs version",
            "git lfs pre-push-check",
            "# git lfs pre-push \"$@\"",
            "make check # git lfs pre-push \"$@\"",
            "echo git lfs pre-push",
            "echo \"add git lfs pre-push to your hook\"",
            "command -v git-lfs >/dev/null",
            "git push\nlfs pre-push",
            "./my-git lfs pre-push",
        ] {
            assert!(!calls_lfs(other.as_bytes()), "{other}");
        }
    }

    #[test]
    fn only_the_hook_of_git_lfs_itself_is_relied_on() {
        let folder = tempfile::tempdir().unwrap();
        let hook = folder.path().join(SENDS);
        let sender = || Sender { hook: hook.clone(), file: hook.clone(), is_inside: true };
        let write = |text: &str| {
            fs::write(&hook, text).unwrap();
            #[cfg(unix)]
            fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o755)).unwrap();
        };
        assert!(!sender().is_of_lfs(), "there is none");
        assert!(calls_lfs(OWN_HOOK.as_bytes()));
        write(OWN_HOOK);
        assert!(sender().is_of_lfs() && sender().sends().unwrap());
        for other in [
            "#!/bin/sh\nexit 0\ngit lfs pre-push \"$@\"\n",
            "#!/bin/sh\nwhile read -r line; do :; done\ngit lfs pre-push \"$@\"\n",
            "#!/bin/sh\ngit lfs pre-push --dry-run \"$@\"\n",
            &OWN_HOOK.replace("exit 2", "exit 0"),
        ] {
            write(other);
            assert!(!sender().is_of_lfs() && sender().sends().unwrap(), "{other}");
        }
        #[cfg(unix)]
        {
            write(OWN_HOOK);
            fs::set_permissions(&hook, std::os::unix::fs::PermissionsExt::from_mode(0o644)).unwrap();
            assert!(!sender().is_of_lfs(), "Git passes over it");
        }
    }

    /// The three forms of Husky 9, and what only looks like it.
    #[test]
    fn a_hook_of_husky_is_followed_to_the_users_own_file() {
        let folder = tempfile::tempdir().unwrap();
        let hooks = folder.path().join(".husky/_");
        fs::create_dir_all(&hooks).unwrap();
        let hook = hooks.join(SENDS);
        let own = || Some(folder.path().join(".husky").join(SENDS));
        let between = "#!/usr/bin/env sh\nexport PATH=\"node_modules/.bin:$PATH\"\nsh -e \"$s\" \"$@\"\nc=$?\n";
        let write = |name: &str, text: &str| fs::write(hooks.join(name), text).unwrap();
        write(SENDS, "#!/usr/bin/env sh\n. \"$(dirname \"$0\")/h\"");
        assert_eq!(handed_over(&hook), None, "what runs is not there");
        write("h", between);
        assert_eq!(handed_over(&hook), own());
        write(SENDS, "#!/usr/bin/env sh\n. \"${0%/*}/h\"\n");
        assert_eq!(handed_over(&hook), own());
        write(SENDS, "#!/usr/bin/env sh\n. \"${0%/*}/h\"\nmake check\n");
        assert_eq!(handed_over(&hook), None);
        write(SENDS, "#!/usr/bin/env sh\n. \"${0%/*}/h\"\n");
        write("h", "exit 0\n");
        assert_eq!(handed_over(&hook), None);
        assert_eq!(handed_over(&folder.path().join(".husky").join(SENDS)), None);
    }

    #[test]
    fn a_folder_lies_where_its_links_lead() {
        let folder = tempfile::tempdir().unwrap();
        let (own, other) = (folder.path().join("own"), folder.path().join("other"));
        fs::create_dir_all(own.join("hooks")).unwrap();
        fs::create_dir(&other).unwrap();
        assert!(lies_in(&own.join("hooks"), &own) && lies_in(&own.join("not/yet"), &own));
        assert!(!lies_in(&other, &own) && !lies_in(&own.join("not/../../other"), &own) && !lies_in(&folder.path().join("own2"), &own));
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(&other, own.join("link")).unwrap();
            std::os::unix::fs::symlink(folder.path().join("nothing"), own.join("nowhere")).unwrap();
            std::os::unix::fs::symlink(&own, folder.path().join("way")).unwrap();
            assert!(!lies_in(&own.join("link"), &own) && !lies_in(&own.join("link/new"), &own) && !lies_in(&own.join("nowhere"), &own));
            assert!(lies_in(&folder.path().join("way/hooks"), &own));
        }
    }

    #[test]
    fn what_git_reads_itself_is_known() {
        for (name, is_own) in
            [(".gitattributes", true), ("a/.gitignore", true), (".lfsconfig", true), ("a/.gitkeep", false), (".github/bow.psd", false)]
        {
            assert_eq!(is_read_by_git(&RepoPath::new(name).unwrap()), is_own, "{name}");
        }
    }

    #[test]
    fn only_ordinary_files_are_read_and_each_once() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let text = format!("100644 {id} 0\ta\nb\0100755 {id} 1\tc\0100644 {id} 2\tc\0120000 {id} 0\tlink\0160000 {id} 0\tsub\0");
        let names = ["a\nb", "c"].map(|name| RepoPath::new(name).unwrap());
        assert_eq!(parse_plain(text.as_bytes()).unwrap(), names);
        assert!(parse_plain(b"").unwrap().is_empty());
        assert!(parse_plain(b"100644 x 0\ta").is_err() && parse_plain(b"100644 x 0 a\0").is_err());
    }

    #[test]
    fn what_was_written_is_taken_out_again_unless_somebody_else_wrote() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("a");
        let failure = || Failure::new(FailureKind::DiskFull);
        let lines = [b"*.psd x".to_vec()];
        for on_disk in [None, Some(b"one\r\ntwo".to_vec())] {
            if let Some(old) = &on_disk {
                fs::write(&file, old).unwrap();
            }
            let attributes = Attributes { file: file.clone(), on_disk: on_disk.clone(), staged: Vec::new() };
            let written = attributes.write(&lines).unwrap();
            assert_eq!(fs::read(&file).ok(), written);
            assert_eq!(attributes.take_back(written.as_deref(), failure()), failure());
            assert_eq!(fs::read(&file).ok(), on_disk);
            let written = attributes.write(&lines).unwrap();
            fs::write(&file, "theirs").unwrap();
            assert!(attributes.take_back(written.as_deref(), failure()).details.contains(".gitattributes"));
            assert_eq!(fs::read(&file).unwrap(), b"theirs");
            assert_eq!(attributes.write(&lines).unwrap_err().kind, FailureKind::ChangedMeanwhile);
            fs::remove_file(&file).unwrap();
        }
    }

    proptest! {
        #[test]
        fn any_name_is_read_back(name in proptest::collection::vec(1u8.., 1..30)) {
            let Ok(path) = RepoPath::new(&name[..]) else { return Ok(()) };
            let wanted = [&b"/"[..], &escaped(path.as_bytes())].concat();
            let line = line(&Ignored::File(path));
            prop_assert!(!line.contains(&b'\n') && !line.contains(&b'\r'));
            let (pattern, rest) = read(&line);
            prop_assert_eq!(pattern, wanted);
            prop_assert_eq!(&rest[..], TO_LFS);
        }

        #[test]
        fn no_hook_is_too_odd(text in "[gitlfspre-sh #;&|(!=/\\n]{0,40}", other in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = (calls_lfs(text.as_bytes()), calls_lfs(&other));
        }

        #[test]
        fn no_answer_is_too_odd(answer in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = parse_plain(&answer);
        }
    }
}
