//! The history: `git log -z` with a format that ends every field with a NUL.

use asya_for_git_model::{Commit, Failure, FailureKind, ObjectId, Person, RefName, Revision, Signature, SignatureState};

use crate::{
    Repository,
    bytes::{self, Malformed},
    run::Output,
};

/// `%an` and not `%aN`: the names as they were written, as every service shows them.
const FORMAT: &str = "--format=%H%x00%P%x00%an%x00%ae%x00%ad%x00%cn%x00%ce%x00%cd%x00%D%x00%B";
const FIELDS: usize = 10;
/// What a user's configuration could change in it is said again here. `log.showSignature` would start a program.
const PLAIN: &[&str] = &[
    "-z",
    "--no-show-signature",
    "--no-notes",
    "--no-color",
    "--no-patch",
    "--encoding=UTF-8",
    "--date=raw",
    "--decorate=full",
    "--decorate-refs=refs/tags/",
    FORMAT,
];

impl Repository {
    /// A page of the history that ends at `from`, or of the commits in a [`Revision::Range`], the newest first. Empty in a repository without a commit.
    ///
    /// Each page walks over the ones before it. A list that is scrolled anywhere takes [`history`](Self::history) once and then
    /// [`commits`](Self::commits).
    ///
    /// # Errors
    /// If there is no such revision or git fails.
    pub async fn log(&self, from: &Revision, skip: usize, count: usize) -> Result<Vec<Commit>, Failure> {
        let answer = self.command("log").options(PLAIN).number("--skip=", skip).number("--max-count=", count).end_of_options().value(from);
        self.unless_unborn(from, answer.no_paths().done().await, |answer| Ok(parse(&answer)?)).await
    }

    /// The ids of the same history, at most `count`: 100 000 of them are 4 MB. Later commits don't move the places in this list.
    ///
    /// # Errors
    /// If there is no such revision or git fails.
    pub async fn history(&self, from: &Revision, count: usize) -> Result<Vec<ObjectId>, Failure> {
        let answer = self.command("rev-list").number("--max-count=", count).end_of_options().value(from);
        self.unless_unborn(from, answer.no_paths().done().await, |answer| Ok(parse_ids(&answer)?)).await
    }

    /// These commits, in this order.
    ///
    /// # Errors
    /// If one is not there or git fails.
    pub async fn commits(&self, ids: &[ObjectId]) -> Result<Vec<Commit>, Failure> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let question = ids.iter().flat_map(|id| format!("{id}\n").into_bytes()).collect();
        let answer = self.command("log").options(PLAIN).options(&["--no-walk=unsorted", "--stdin"]).input(question).done().await?;
        Ok(parse(&answer.stdout)?)
    }

    /// The commits these lead to, tags among them, that are on no branch, here or at a remote, at no tag, and not in what any worktree has checked out:
    /// the newest first, at most `count`.
    pub(crate) async fn on_no_branch(&self, ids: &[&ObjectId], count: usize) -> Result<Vec<Commit>, Failure> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let question = ids.iter().flat_map(|id| format!("{id}\n").into_bytes()).collect();
        // `--all` without any ref is `HEAD` of every worktree, and none where nothing was committed yet. Our own refs must not count. The second `--not` ends
        // the first also for a git before 2.42, where it is not said whether it holds for the input.
        let others = ["--not", "--exclude=refs/*", "--all", "--branches", "--remotes", "--tags", "--not", "--stdin"];
        let answer = self.command("log").options(PLAIN).number("--max-count=", count).options(&others).input(question).done().await?;
        Ok(parse(&answer.stdout)?)
    }

    /// How many commits only the first has, and how many only the second.
    ///
    /// # Errors
    /// If there is no such revision or git fails.
    pub async fn ahead_behind(&self, first: &Revision, second: &Revision) -> Result<(u32, u32), Failure> {
        let both = Revision::Since(Box::new(first.clone()), Box::new(second.clone()));
        let answer = self.command("rev-list").options(&["--left-right", "--count"]).end_of_options().value(&both).no_paths().done().await?;
        Ok(parse_counts(&answer.stdout)?)
    }

    /// What Git says about the signature of a commit. This starts the program the user has set for signatures.
    ///
    /// # Errors
    /// If there is no such commit or git fails.
    pub async fn signature(&self, commit: &ObjectId) -> Result<SignatureState, Failure> {
        let command = self.command("log").options(&["--no-show-signature", "--no-patch", "--max-count=1", "--format=%G?"]).end_of_options();
        let answer = command.value(commit).no_paths().done().await?;
        Ok(state(bytes::one_answer(&answer.stdout))?)
    }

    /// The commits before one, as Git sees them: at the end of a shallow history there are none.
    pub(crate) async fn parents(&self, commit: &ObjectId) -> Result<Vec<ObjectId>, Failure> {
        let command = self.command("rev-list").options(&["--parents", "--max-count=1"]).end_of_options();
        let answer = command.value(commit).no_paths().done().await?;
        let line = bytes::one_answer(&answer.stdout);
        Ok(line.split(|&byte| byte == b' ').skip(1).map(|id| bytes::id(id).ok_or(Malformed("a parent"))).collect::<Result<_, _>>()?)
    }

    /// Whether nothing was committed yet on the branch that is checked out: `HEAD` names a branch, and nothing at all stands under that name. A ref that
    /// is damaged, as after a power cut, has no commit either, but there the history is not empty, only its end is lost.
    pub(crate) async fn is_unborn(&self) -> Result<bool, Failure> {
        let head = self.command("rev-parse").options(&["--verify", "--quiet", "HEAD"]).done_with(&[0, 1]).await?;
        if head.code == Some(0) {
            return Ok(false);
        }
        let named = self.command("symbolic-ref").options(&["--quiet", "HEAD"]).run().await?;
        let branch = RefName::new(bytes::one_answer(&named.stdout)).ok().filter(|name| named.code == Some(0) && name.branch().is_some());
        let Some(branch) = branch else { return Err(damaged(&named.stderr)) };
        // It lists the refs below this name too, and says of one that can't be read that it passes over it.
        let there = self.command("for-each-ref").option("--format=%(refname)").value(&branch).done().await?;
        let is_there = there.stdout.split(|&byte| byte == b'\n').any(|line| line == branch.as_bytes());
        if is_there || !there.stderr.is_empty() { Err(damaged(&there.stderr)) } else { Ok(true) }
    }

    async fn unless_unborn<T>(
        &self,
        from: &Revision,
        answer: Result<Output, Failure>,
        read: impl FnOnce(Vec<u8>) -> Result<Vec<T>, Failure>,
    ) -> Result<Vec<T>, Failure> {
        match answer {
            Ok(answer) => read(answer.stdout),
            Err(_) if *from == Revision::Head && self.is_unborn().await? => Ok(Vec::new()),
            Err(failure) => Err(failure),
        }
    }
}

/// What is checked out can't be read.
pub(super) fn damaged(said: &[u8]) -> Failure {
    Failure::with_details(FailureKind::BranchDamaged, bytes::text(said).trim())
}

pub(super) fn parse(answer: &[u8]) -> Result<Vec<Commit>, Malformed> {
    bytes::records(answer, FIELDS)?
        .into_iter()
        .map(|record| {
            let [id, parents, author, author_email, authored, committer, committer_email, committed, refs, message] = record[..] else {
                return Err(Malformed("a commit"));
            };
            let (summary, body, co_authors) = parse_message(&bytes::text(message));
            Ok(Commit {
                id: bytes::id(id).ok_or(Malformed("the id of a commit"))?,
                parents: parents
                    .split(|&byte| byte == b' ')
                    .filter(|id| !id.is_empty())
                    .map(|id| bytes::id(id).ok_or(Malformed("a parent")))
                    .collect::<Result<_, _>>()?,
                summary,
                body,
                author: signature(author, author_email, authored),
                committer: signature(committer, committer_email, committed),
                co_authors,
                tags: refs
                    .split(|&byte| byte == b' ')
                    // `tag: refs/tags/v1, tag: refs/tags/v2`: no name has a space in it.
                    .filter_map(|word| RefName::new(word.strip_suffix(b",").unwrap_or(word)).ok()?.tag())
                    .collect(),
            })
        })
        .collect()
}

fn signature(name: &[u8], email: &[u8], when: &[u8]) -> Signature {
    let (time, offset) = bytes::moment(when);
    Signature { person: Person { name: bytes::text(name), email: bytes::text(email) }, time, offset }
}

/// The first line, the rest, and who else wrote it.
fn parse_message(message: &str) -> (String, String, Vec<Person>) {
    let message = message.trim_start_matches(['\n', '\r']);
    let (summary, rest) = message.split_once('\n').unwrap_or((message, ""));
    let (mut body, mut people) = (Vec::new(), Vec::new());
    for line in rest.lines() {
        match co_author(line) {
            Some(person) if people.contains(&person) => {}
            Some(person) => people.push(person),
            None => body.push(line),
        }
    }
    (summary.trim_end().to_owned(), body.join("\n").trim_matches(['\n', '\r']).trim_end().to_owned(), people)
}

/// `Co-authored-by: Name <address>`, in any capitals.
fn co_author(line: &str) -> Option<Person> {
    const START: &str = "co-authored-by:";
    if !line.get(..START.len())?.eq_ignore_ascii_case(START) {
        return None;
    }
    let (name, email) = line[START.len()..].trim().strip_suffix('>')?.rsplit_once('<')?;
    Some(Person { name: name.trim().to_owned(), email: email.trim().to_owned() })
}

pub(super) fn parse_ids(answer: &[u8]) -> Result<Vec<ObjectId>, Malformed> {
    let answer = bytes::one_answer(answer);
    if answer.is_empty() {
        return Ok(Vec::new());
    }
    answer.split(|&byte| byte == b'\n').map(|id| bytes::id(id).ok_or(Malformed("the id of a commit"))).collect()
}

/// `3 TAB 5 LF`
pub(super) fn parse_counts(answer: &[u8]) -> Result<(u32, u32), Malformed> {
    bytes::split_once(bytes::one_answer(answer), b'\t')
        .and_then(|(first, second)| Some((bytes::number(first)?, bytes::number(second)?)))
        .ok_or(Malformed("the number of commits"))
}

/// The letters of `%G?` (git-log(1)).
fn state(letter: &[u8]) -> Result<SignatureState, Malformed> {
    Ok(match letter {
        b"N" => SignatureState::None,
        b"G" => SignatureState::Good,
        // Good, but by a key nobody vouched for, or whose time was over, or the time of the signature itself.
        b"U" | b"X" | b"Y" => SignatureState::Unknown,
        b"B" | b"R" => SignatureState::Bad,
        b"E" => SignatureState::Unchecked,
        _ => return Err(Malformed("the state of a signature")),
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    #[test]
    fn a_commit_has_everything() {
        let other = "a".repeat(40);
        let answer = format!(
            "{ID}\0{other} {ID}\0Mara\0m@x.example\x001700000000 +0100\0Alex\0a@x.example\x001700000060 -0230\0\
             tag: refs/tags/v2,x, tag: refs/tags/v1\0Fold\n\nWhy.\n\nCo-authored-by: Z <z@x.example>\n\0"
        );
        let commits = parse(answer.as_bytes()).unwrap();
        let commit = &commits[0];
        assert!(commit.is_merge());
        assert_eq!((commit.summary.as_str(), commit.body.as_str()), ("Fold", "Why."));
        assert_eq!((commit.author.person.name.as_str(), commit.author.offset), ("Mara", 60));
        assert_eq!((commit.committer.person.email.as_str(), commit.committer.offset), ("a@x.example", -150));
        assert_eq!(commit.co_authors, [Person { name: "Z".into(), email: "z@x.example".into() }]);
        assert_eq!(commit.tags.iter().map(ToString::to_string).collect::<Vec<_>>(), ["v2,x", "v1"]);
    }

    #[test]
    fn messages_of_every_form() {
        let read = |message: &str| {
            let (summary, body, people) = parse_message(message);
            (summary, body, people.len())
        };
        let wanted = |summary: &str, body: &str, people| (summary.to_owned(), body.to_owned(), people);
        assert_eq!(read(""), wanted("", "", 0));
        assert_eq!(read("One\n"), wanted("One", "", 0));
        assert_eq!(read("\n\nOne\r\nTwo\n"), wanted("One", "Two", 0));
        assert_eq!(read("One\n\n  indented\n"), wanted("One", "  indented", 0));
        assert_eq!(
            read("One\n\nCO-AUTHORED-BY: A <a@x>\nCo-authored-by: A <a@x>\nCo-authored-by: nobody\n"),
            wanted("One", "Co-authored-by: nobody", 1)
        );
        assert_eq!(read("One\n\nçco-authored-b"), wanted("One", "çco-authored-b", 0));
    }

    #[test]
    fn half_an_answer_is_refused() {
        assert_eq!(parse(b"").unwrap(), []);
        assert!(parse(b"x\0").is_err());
        assert!(parse(&b"x\0".repeat(FIELDS)).is_err());
        assert!(parse_ids(b"x\n").is_err());
        assert_eq!(parse_ids(format!("{ID}\n{ID}\n").as_bytes()).unwrap().len(), 2);
    }

    #[test]
    fn counts_and_letters() {
        assert_eq!(parse_counts(b"3\t5\n"), Ok((3, 5)));
        assert!(parse_counts(b"3 5\n").is_err());
        assert_eq!(state(b"G"), Ok(SignatureState::Good));
        assert!(state(b"").is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(any::<u8>(), 0..80), message in "(co-authored-by: ?|[a-zé<>@ ]{0,6}|\r?\n){0,12}") {
            let _ = (parse(&bytes), parse_ids(&bytes), parse_counts(&bytes), parse_message(&message));
            let record = [format!("{ID}\0\0\0\0x\0\0\0y\0").as_bytes(), &bytes.iter().copied().filter(|&byte| byte != 0).collect::<Vec<_>>(), b"\0", message.as_bytes(), b"\0"].concat();
            prop_assert_eq!(parse(&record).unwrap().len(), 1);
        }
    }
}
