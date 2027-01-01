//! Contents that a partial clone left out.
//!
//! Where git needs one it fetches it by itself, in the middle of its work. But it can't be given the way to a sign-in there, since hooks of the repository run
//! beside it. So what an operation needs is fetched before anything is changed, by a command of its own that starts no hook. If there is no connection, the operation does not
//! begin.

use std::collections::HashSet;

use asya_for_git_model::{ChangeKind, Failure, FailureKind, ObjectId, Remote, RepoPath, Revision, Transport};

use super::{Course, index::SUBMODULE};
use crate::{Compared, Control, FileChange, Repository, Wanted, bytes};

/// What a step starts from and what it leads to. None is nothing at all.
pub(super) type Sides = (Option<ObjectId>, Option<ObjectId>);

impl Repository {
    /// Fetches what this file was and is in a comparison, if a partial clone left it out. Nothing that is here changes, and [`diff`](Self::diff) can be asked then.
    ///
    /// # Errors
    /// Those of fetching; `ContentMissing` if it is still not here then, as where the remote is a folder that the user did not choose.
    pub async fn bring_contents(&self, compared: &Compared, file: &Wanted, control: &Control) -> Result<(), Failure> {
        Course::begin(self, control).await?.bring_contents(compared, file).await
    }
}

impl Course<'_> {
    async fn bring_contents(&self, compared: &Compared, file: &Wanted) -> Result<(), Failure> {
        if !self.repository.layout().partial {
            return Ok(());
        }
        let nothing = self.repository.layout().objects.empty_tree();
        let mut wanted = HashSet::new();
        for revisions in self.repository.pairs(compared).await? {
            let mut commits = Vec::new();
            for revision in revisions.iter().filter(|revision| **revision != nothing) {
                if let Revision::Since(from, to) = revision {
                    let (from, to) = (self.commit_of(from).await?, self.commit_of(to).await?);
                    commits.extend(self.parted(&from, &to).await?);
                    commits.push(to);
                } else {
                    commits.push(self.commit_of(revision).await?);
                }
            }
            self.bring_trees(commits.iter()).await?;
            let changed = self.repository.changed(&revisions, Some(file)).await?;
            wanted.extend(changed.iter().flat_map(|file| <[_; 2]>::from(contents(file))).flatten());
        }
        self.bring(wanted.clone()).await?;
        if self.not_here(&wanted).await?.is_empty() { Ok(()) } else { Err(Failure::new(FailureKind::ContentMissing)) }
    }

    /// Before the files go from one commit to another. Without the first, all files of the other are needed.
    pub(super) async fn bring_files(&self, from: Option<&ObjectId>, to: &ObjectId) -> Result<(), Failure> {
        if !self.repository.layout().partial {
            return Ok(());
        }
        self.bring_trees(from.into_iter().chain([to])).await?;
        // A new worktree has no such choice yet, and a bare repository has no files.
        let left_out = if from.is_some() { self.left_out().await? } else { Vec::new() };
        let changed = self.differences(from, Some(to)).await?;
        let wanted = changed.iter().filter(|file| left_out.binary_search(&file.path).is_err()).filter_map(|file| contents(file).1);
        self.bring(wanted.collect()).await
    }

    /// Before commits are made again on `ours`, or taken back.
    pub(super) async fn bring_steps(&self, ours: &ObjectId, commits: &[ObjectId], back: bool) -> Result<(), Failure> {
        if !self.repository.layout().partial {
            return Ok(());
        }
        let mut steps = Vec::new();
        for commit in commits {
            let (before, after) = (self.repository.parents(commit).await?.into_iter().next(), Some(commit.clone()));
            steps.push(if back { (after, before) } else { (before, after) });
        }
        self.bring_sides(ours, &steps).await
    }

    /// Before what each of these steps did is joined with `ours`.
    pub(super) async fn bring_sides(&self, ours: &ObjectId, steps: &[Sides]) -> Result<(), Failure> {
        if !self.repository.layout().partial {
            return Ok(());
        }
        let commits: Vec<_> = steps.iter().flat_map(|(before, after)| [before, after]).flatten().chain([ours]).collect();
        self.bring_trees(commits.into_iter()).await?;
        let left_out = self.left_out().await?;
        let mut wanted = HashSet::new();
        for (before, after) in steps {
            let theirs = self.differences(before.as_ref(), after.as_ref()).await?;
            let here = self.differences(before.as_ref(), Some(ours)).await?;
            let (touched_there, touched_here) = (names(&theirs), names(&here));
            for file in &theirs {
                // Git takes the other content as it is where only they have changed it, and a sparse checkout does not write it.
                let is_only_noted = left_out.binary_search(&file.path).is_ok() && !touched_here.contains(&file.path);
                let (old, new) = contents(file);
                wanted.extend([old, new].into_iter().flatten().filter(|_| !is_only_noted));
            }
            // Where both have changed it all three are read, and those that came or went are compared to find renamed ones.
            let is_read = |file: &&FileChange| {
                matches!(file.kind, ChangeKind::Added | ChangeKind::Deleted)
                    || std::iter::once(&file.path).chain(&file.from).any(|name| touched_there.contains(name))
            };
            wanted.extend(here.iter().filter(is_read).flat_map(|file| <[_; 2]>::from(contents(file))).flatten());
        }
        self.bring(wanted).await
    }

    /// The commit where two lines of history parted. None if they have none in common.
    pub(super) async fn parted(&self, one: &ObjectId, other: &ObjectId) -> Result<Option<ObjectId>, Failure> {
        // 1: there is none.
        let answer = self.repository.command("merge-base").value(one).value(other).done_with(&[0, 1]).await?;
        Ok(bytes::id(bytes::one_answer(&answer.stdout)))
    }

    async fn differences(&self, from: Option<&ObjectId>, to: Option<&ObjectId>) -> Result<Vec<FileChange>, Failure> {
        let revision =
            |id: Option<&ObjectId>| id.map_or_else(|| self.repository.layout().objects.empty_tree(), |id| Revision::Object(id.clone()));
        self.repository.changed(&[revision(from), revision(to)], None).await
    }

    /// A clone can have left out the folders too. One that is fetched comes with all that are in it.
    async fn bring_trees<'c>(&self, commits: impl Iterator<Item = &'c ObjectId>) -> Result<(), Failure> {
        let input = commits.flat_map(|id| format!("{id}\n").into_bytes()).collect();
        let options = ["--objects", "--no-walk", "--filter=blob:none", "--missing=print", "--stdin"];
        let answer = self.repository.command("rev-list").options(&options).input(input).done().await?;
        self.fetch_contents(&missing(&answer.stdout)).await
    }

    async fn bring(&self, wanted: HashSet<ObjectId>) -> Result<(), Failure> {
        self.fetch_contents(&self.not_here(&wanted).await?).await
    }

    async fn not_here(&self, wanted: &HashSet<ObjectId>) -> Result<Vec<ObjectId>, Failure> {
        let here: HashSet<_> = match self.kinds(&wanted.iter().collect::<Vec<_>>()).await {
            Ok(here) => here.into_iter().map(|(id, _)| id).collect(),
            // A git that does not know `GIT_NO_LAZY_FETCH` ends at the first one that is missing. Those that are here are not fetched again.
            Err(failure) if failure.kind == FailureKind::ContentMissing => HashSet::new(),
            Err(failure) => return Err(failure),
        };
        Ok(wanted.difference(&here).cloned().collect())
    }

    /// As git itself fetches them (`promisor-remote.c`).
    async fn fetch_contents(&self, ids: &[ObjectId]) -> Result<(), Failure> {
        if ids.is_empty() {
            return Ok(());
        }
        let Some(remote) = self.promisor().await? else { return Ok(()) };
        let is_folder = remote.fetch.as_ref().is_none_or(|address| address.transport() == Transport::Local);
        if is_folder && !self.control.folders {
            // No sign-in is needed there, so git can do it by itself.
            return Ok(());
        }
        let options = ["--no-tags", "--no-prune", "--no-write-fetch-head", "--no-auto-maintenance", "--filter=blob:none", "--stdin"];
        let command = self.reaching("fetch", remote.fetch.as_ref())?.setting("fetch.negotiationAlgorithm=noop").options(&options);
        let input = ids.iter().flat_map(|id| format!("{id}\n").into_bytes()).collect();
        self.fetched(command.option("--recurse-submodules=no").value(&remote.name).input(input)).await
    }

    /// The remote that has promised to have what is missing.
    async fn promisor(&self) -> Result<Option<Remote>, Failure> {
        let promised = r"^(extensions\.partialclone|remote\..*\.promisor)$";
        let answer = self.repository.command("config").options(&["-z", "--get-regexp", promised]).done_with(&[0, 1]).await?;
        let Some(name) = promisor_in(&answer.stdout) else { return Ok(None) };
        Ok(self.repository.remotes().await?.into_iter().find(|remote| remote.name.as_bytes() == name))
    }
}

/// Every name that one of these files has or had.
fn names(files: &[FileChange]) -> HashSet<&RepoPath> {
    files.iter().flat_map(|file| std::iter::once(&file.path).chain(&file.from)).collect()
}

/// The contents before and after. The commit of a submodule is none: it is in another repository.
fn contents(file: &FileChange) -> (Option<ObjectId>, Option<ObjectId>) {
    let of = |mode: Option<u32>, id: &Option<ObjectId>| id.clone().filter(|_| mode != Some(SUBMODULE));
    (of(file.modes.0, &file.old), of(file.modes.1, &file.new))
}

/// Of `rev-list --missing=print`: a line with `?` and an id for each that is not here.
fn missing(answer: &[u8]) -> Vec<ObjectId> {
    answer.split(|&byte| byte == b'\n').filter_map(|line| bytes::id(line.strip_prefix(b"?")?)).collect()
}

/// `key LF value NUL`, without `LF` and value for a key that stands alone, which means yes.
fn promisor_in(answer: &[u8]) -> Option<&[u8]> {
    answer.split(|&byte| byte == 0).find_map(|line| {
        let (key, value) = bytes::split_once(line, b'\n').map_or((line, None), |(key, value)| (key, Some(value)));
        if key == b"extensions.partialclone" {
            // So it was noted before 2.21.
            return value;
        }
        let is_no = value.is_some_and(|value| ["false", "no", "off", "0", ""].iter().any(|no| value.eq_ignore_ascii_case(no.as_bytes())));
        key.strip_prefix(b"remote.")?.strip_suffix(b".promisor").filter(|_| !is_no)
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn what_is_missing_is_read() {
        let id = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";
        let text = format!("{id}\n?{id}\n{id} a folder\n?\n");
        assert_eq!(missing(text.as_bytes()), [ObjectId::parse(id).unwrap()]);
    }

    #[test]
    fn who_promised_is_found() {
        assert_eq!(promisor_in(b"remote.a.promisor\nfalse\0remote.b.c.promisor\ntrue\0"), Some(&b"b.c"[..]));
        assert_eq!(promisor_in(b"remote.a.promisor\0"), Some(&b"a"[..]));
        assert_eq!(promisor_in(b"extensions.partialclone\norigin\0"), Some(&b"origin"[..]));
        assert_eq!(promisor_in(b""), None);
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = (missing(&bytes), promisor_in(&bytes));
        }
    }
}
