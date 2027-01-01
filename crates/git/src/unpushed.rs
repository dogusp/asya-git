//! Commits that no branch at a remote has, as far as is known here.

use asya_for_git_model::{Failure, ObjectId, Revision};

use crate::{Repository, bytes};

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
}
