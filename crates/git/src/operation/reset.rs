//! Moving the branch to another commit.
//!
//! *Can lose*: the commits after it, what is staged, and with [`ResetKind::Hard`] the changes in the files. All three are behind an [`Undo`](super::Undo).
//! What a stash would not keep is looked for first.
//! *Cut off*: the changes are a stash before anything moves, and the branch moves in one step. If the index can't follow it, the branch goes back.

use asya_for_git_model::{Failure, FailureKind, ObjectId, Revision, Tracking};

use super::{Control, Course, Takes, branch_of, keep::Record, nothing_waits};
use crate::Repository;

/// What goes along with the branch.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResetKind {
    /// Only the branch: what differs is staged.
    Soft,
    /// The index too: what differs is a change in the files.
    Mixed,
    /// The files too. New files that Git does not know stay.
    Hard,
}

impl Repository {
    /// Moves the branch that is checked out to another commit.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if `seen` is not the newest commit any more, `Conflicts` while something waits, `WouldOverwrite` if new files stand where old ones come
    /// back or only the name of one was added (`git add --intent-to-add`). Nothing was changed then.
    pub async fn reset(&self, to: &ObjectId, seen: &ObjectId, kind: ResetKind, control: &Control) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.head_as_seen(Some(seen)).await?;
        nothing_waits(&status)?;
        let to = course.commit_of(&Revision::Object(to.clone())).await?;
        let changed = status.changes.iter().any(|change| change.tracking == Tracking::Tracked);
        if kind == ResetKind::Hard {
            course.bring_files(Some(seen), &to).await?;
            course.nothing_in_the_way(Some(seen), &to).await?;
            if changed {
                course.can_be_put_aside(&status, false).await?;
            }
        }
        course.go_on()?;
        let mut record = Record::new(&course, Takes::Reset).moving(branch_of(&status.head), Some(seen.clone()), None);
        record.follow = kind == ResetKind::Hard;
        if kind == ResetKind::Mixed {
            record.index = Some((course.staged_tree().await?, None));
        }
        let mut kept = course.keep(record).await?;

        if kind == ResetKind::Hard && changed {
            match course.push_stash(b"asya-for-git: (before a reset)", false).await {
                Ok(stash) => {
                    // The record holds it before the list lets go of it.
                    kept.record.away = Some(stash.clone());
                    course.rewrite_record(&mut kept).await?;
                    if let Some((place, _)) = course.place_of(&stash).await? {
                        course.take_out(&stash, place).await?;
                    }
                }
                // Only something in a submodule changed, and a reset does not touch that.
                Err(failure) if failure.kind == FailureKind::NothingToCommit => {}
                Err(failure) => {
                    course.forget(&kept).await?;
                    return Err(failure);
                }
            }
        }
        if let Err(failure) = course.move_to(seen, &to, kind).await {
            if course.at(None).await?.as_ref() == Some(seen) {
                if let Some(away) = &kept.record.away {
                    course.give_back(away).await?;
                }
                course.forget(&kept).await?;
                return Err(failure);
            }
        }
        course.finish(kept).await
    }
}

impl Course<'_> {
    async fn move_to(&self, from: &ObjectId, to: &ObjectId, kind: ResetKind) -> Result<(), Failure> {
        self.head_to(Some(from), Some(to), kind == ResetKind::Hard).await?;
        if kind == ResetKind::Mixed {
            let index = self.unlocked(|| self.tidy("read-tree").option("--reset").value(&Revision::Object(to.clone()))).await;
            if let Err(failure) = index {
                // The index is as it was, so with the branch back nothing has happened.
                self.head_to(Some(to), Some(from), false).await?;
                return Err(failure);
            }
            self.refresh().await;
        }
        Ok(())
    }
}
