//! Where a commit came to lie. Hooks run while git makes it, for as long as they like, and other programs don't wait for us: the branch can have moved before it and after
//! it, and another branch can be checked out.
//!
//! A commit is only taken off a branch if it is proven to be ours and to do harm there. In every other case nothing moves.

use std::{
    collections::HashSet,
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use asya_for_git_model::{Failure, ObjectId, RefName, Revision};

use super::{CommitRequest, Course};
use crate::{bytes, run::Raw};

/// Hooks put no more commits than this on top of one.
const ON_TOP: usize = 20;

/// What is known of the commit that git was to make.
pub(super) struct Made {
    /// The tree of our index before git ran and after it. A hook before the commit can change it, and a commit that a hook makes after it uses the same index: so
    /// ours can have either.
    pub(super) trees: [ObjectId; 2],
    /// When git was started.
    pub(super) since: SystemTime,
    /// Git said that it is done.
    pub(super) is_done: bool,
}

impl Course<'_> {
    /// Our commit, if it lies where it belongs: at `top`, or below commits that were made on top of it, as a `post-commit` hook can.
    pub(super) async fn landed(
        &self,
        wanted: &CommitRequest,
        old_parents: &[ObjectId],
        top: &ObjectId,
        made: &Made,
    ) -> Result<Option<ObjectId>, Failure> {
        let mut next = Some(top.clone());
        for _ in 0..=ON_TOP {
            // What was there before is not ours, also if its content is the same, as with an amend that only changes the message.
            let Some(commit) = next.filter(|commit| wanted.seen.as_ref() != Some(commit)) else { break };
            let parents = self.repository.parents(&commit).await?;
            if parents == old_parents {
                // A hook may have changed it again, and git said that it is there. Without a branch this could be that of a branch somebody went to.
                let is_its_place = made.is_done && commit == *top && wanted.on.is_some();
                return Ok((is_its_place || self.is_ours(wanted, &commit, made).await?).then_some(commit));
            }
            next = parents.into_iter().next();
        }
        Ok(None)
    }

    /// Hooks before it and after it can both have changed the index, and then neither tree is its own; its message still tells. That is enough to leave it where it is, and not
    /// enough to take one away.
    async fn is_ours(&self, wanted: &CommitRequest, commit: &ObjectId, made: &Made) -> Result<bool, Failure> {
        let tree = self.commit_tree(commit).await?;
        let has_our_content = made.trees.contains(&tree);
        if has_our_content && made.is_done {
            return Ok(true);
        }
        let known = self.repository.commits(std::slice::from_ref(commit)).await?;
        let message = wanted.text.message();
        let summary = message.lines().next().unwrap_or_default();
        let has_our_words = !summary.is_empty() && known.first().is_some_and(|known| known.summary == summary);
        if made.is_done || has_our_words {
            return Ok(has_our_words && (made.is_done || has_our_content));
        }
        // Git said that it failed. An empty commit of somebody else has the content of an empty one of ours.
        let is_empty = match &wanted.seen {
            Some(seen) => self.commit_tree(seen).await? == tree,
            None => false,
        };
        Ok(has_our_content && !is_empty)
    }

    /// Somebody committed between our look and the one of git. Ours came on top of theirs without knowing it, and takes back what it did. So it is taken off again, if all of that
    /// is certain: it has our content, it was made just now, and a file that they changed is in it as it was before.
    pub(super) async fn take_off(&self, wanted: &CommitRequest, top: &ObjectId, made: &Made) -> Result<(), Failure> {
        if self.checked_out().await? != wanted.on || self.commit_tree(top).await? != made.trees[1] || !self.is_new(top, made).await? {
            return Ok(());
        }
        let parents = self.repository.parents(top).await?;
        let theirs = if wanted.amend {
            // It took the place of theirs, so both have the same parents. One that was only put on top of ours has others.
            match self.place_before(b"HEAD@{1}").await? {
                Some(theirs) if self.repository.parents(&theirs).await? == parents => Some(theirs),
                _ => None,
            }
        } else {
            parents.into_iter().next()
        };
        let Some(theirs) = theirs.filter(|theirs| wanted.seen.as_ref() != Some(theirs)) else { return Ok(()) };
        let before =
            wanted.seen.as_ref().map_or_else(|| self.repository.layout().objects.empty_tree(), |seen| Revision::Object(seen.clone()));
        let changed = self.repository.changed(&[before, Revision::Object(theirs.clone())], None).await?;
        let names: HashSet<_> = changed.into_iter().flat_map(|file| std::iter::once(file.path).chain(file.from)).collect();
        let names: Vec<_> = names.into_iter().collect();
        let was = self.entries(wanted.seen.as_ref(), &names).await?;
        let (there, now) = (self.entries(Some(&theirs), &names).await?, self.entries(Some(top), &names).await?);
        if names.iter().any(|name| now.get(name) == was.get(name) && was.get(name) != there.get(name)) {
            self.head_to(Some(top), Some(&theirs), false).await?;
        }
        Ok(())
    }

    /// Somebody switched to another branch at the same commit while the hooks ran, and git put ours there. It is taken off again.
    pub(super) async fn landed_elsewhere(&self, wanted: &CommitRequest, parents: &[ObjectId], made: &Made) -> Result<bool, Failure> {
        let Some(here) = self.at(None).await?.filter(|here| wanted.seen.as_ref() != Some(here)) else { return Ok(false) };
        let is_ours = self.repository.parents(&here).await? == parents
            && made.trees.contains(&self.commit_tree(&here).await?)
            // The branch can have had such a commit long before.
            && self.is_new(&here, made).await?;
        if is_ours {
            self.head_to(Some(&here), wanted.seen.as_ref(), false).await?;
        }
        Ok(is_ours)
    }

    /// Whether our commit, which was to be on no branch, was made on one that somebody checked out while the hooks ran. A branch that began at it or was brought up to it later is not meant.
    pub(super) async fn came_to_a_branch(&self, seen: Option<&ObjectId>) -> Result<bool, Failure> {
        let Some(branch) = self.checked_out().await? else { return Ok(false) };
        let branch = branch.to_ref();
        let before = self.place_before(&[branch.as_bytes(), b"@{1}"].concat()).await?;
        Ok(before.as_ref() == seen && self.last_move(&branch).await?.starts_with(b"commit"))
    }

    /// It was committed since git was started. Git counts whole seconds.
    async fn is_new(&self, commit: &ObjectId, made: &Made) -> Result<bool, Failure> {
        let since = Duration::from_secs(made.since.duration_since(UNIX_EPOCH).unwrap_or_default().as_secs());
        let known = self.repository.commits(std::slice::from_ref(commit)).await?;
        Ok(known.first().is_some_and(|known| known.committer.time >= UNIX_EPOCH + since))
    }

    /// Where `HEAD` or a branch stood before its last move, if git keeps a log of that. `place` is `<ref>@{1}`.
    async fn place_before(&self, place: &[u8]) -> Result<Option<ObjectId>, Failure> {
        let command = self.repository.command("rev-parse").options(&["--verify", "--quiet"]).value(&Raw(place));
        let answer = command.run().await?;
        Ok(if answer.code == Some(0) { bytes::id(bytes::one_answer(&answer.stdout)) } else { None })
    }

    /// What git noted of the last move of a branch: `commit: …` of a commit, `merge …` or `reset: …` of others. Empty without a log.
    async fn last_move(&self, name: &RefName) -> Result<Vec<u8>, Failure> {
        let options = ["--walk-reflogs", "--max-count=1", "--no-show-signature", "--no-color", "--no-patch", "--format=%gs"];
        let answer = self.repository.command("log").options(&options).end_of_options().value(name).no_paths().run().await?;
        Ok(if answer.code == Some(0) { answer.stdout } else { Vec::new() })
    }
}
