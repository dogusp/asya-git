//! Commits that no branch at a remote has, as far as is known here.

use asya_for_git_model::{Failure, ObjectId, RemoteName, Revision};

use crate::{
    Repository, bytes,
    run::{Command, Raw},
};

impl Repository {
    /// The commits of this history that are on no branch of any remote, the newest first, at most `count`.
    ///
    /// # Errors
    /// If there is no such revision, as before the first commit, or git fails.
    pub async fn on_no_remote(&self, from: &Revision, count: usize) -> Result<Vec<ObjectId>, Failure> {
        // The second `--not` ends the first: what comes after it counts as it is.
        let question = self.command("rev-list").number("--max-count=", count).options(&["--not", "--remotes", "--not"]);
        let answer = question.end_of_options().value(from).no_paths().done().await?;
        // Each line is an id; git writes nothing else there.
        Ok(answer.stdout.split(|&byte| byte == b'\n').filter_map(bytes::id).collect())
    }

    /// How many commits these bring along that are on no branch of this remote. Each is the id of a commit or of a tag. What only another remote has counts:
    /// that one can be private.
    ///
    /// Git compares `--remotes=` with the whole name behind `refs/remotes/`, and its `*` also stands for a `/`. So what belongs to a remote `origin/x` is left out for
    /// `origin`. Nobody can tell `x/main` at `origin` from `main` at `origin/x`; such commits count as not there, which only asks once too often. The name of a remote has
    /// none of the letters that mean something in a pattern.
    ///
    /// # Errors
    /// If one of them is gone, or git fails.
    pub async fn count_beyond(&self, remote: &RemoteName, from: &[ObjectId]) -> Result<usize, Failure> {
        if from.is_empty() {
            return Ok(0);
        }
        let below = |name: &[u8]| [name, b"/"].concat();
        let all = |name: &[u8]| [name, b"/*"].concat();
        let remotes = self.remote_names().await?;
        let inner = remotes.iter().map(|(other, _)| other.as_bytes()).filter(|other| other.starts_with(&below(remote.as_bytes())));
        // The second `--not` ends the first. `--exclude` counts for the next `--remotes` alone (git-rev-list(1)).
        let question = self.command("rev-list").options(&["--count", "--not"]);
        let question = inner.fold(question, |question, other| question.glued("--exclude=", &Raw(&all(other))));
        let question = question.glued("--remotes=", &Raw(&all(remote.as_bytes()))).option("--not").end_of_options();
        let answer = from.iter().fold(question, Command::value).no_paths().done().await?;
        Ok(bytes::number(bytes::one_answer(&answer.stdout)).ok_or(bytes::Malformed("how many commits there are"))?)
    }
}
