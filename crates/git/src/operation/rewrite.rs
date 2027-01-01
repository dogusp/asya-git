//! Commits in another order, several made into one, another message.
//!
//! *Can lose*: the commits as they were, which are behind an [`Undo`](super::Undo).
//! *Cut off*: `rebase --abort`.

use std::collections::HashSet;

use asya_for_git_model::{CommitText, Failure, FailureKind, ObjectId, OperationKind, Revision};
use tempfile::TempDir;

use super::{
    Control, Course, Joined, NO_FOLDER_RENAMES, Takes, branch_of,
    keep::{Kept, Record},
    nothing_waits,
};
use crate::{Repository, failure::of_system, run::Command};

/// The editor that git starts for a message. After a conflict it is started for a commit that keeps its own message too, so it looks at what git does just now:
/// the last line of the steps that are done. Only what every shell has in itself is used, and `cat`.
const EDITOR: &str =
    r#"asya() { while read -r word _; do last=$word; done <"$ASYA_DONE"; case $last in r*|s*) cat "$ASYA_MESSAGE" >"$1";; esac; }; asya"#;

/// What becomes of a commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// It is made again as it is.
    Pick(ObjectId),
    /// It is joined with the one before it.
    Squash(ObjectId),
    /// It gets the new message.
    Reword(ObjectId),
}

impl Step {
    fn commit(&self) -> &ObjectId {
        match self {
            Self::Pick(id) | Self::Squash(id) | Self::Reword(id) => id,
        }
    }
}

impl Repository {
    /// Makes the commits after `base` again, the oldest first, each exactly once. Without a `base` it starts with the very first commit. There is one new
    /// message, for the commits that are joined or for the one that is renamed.
    ///
    /// # Errors
    /// `ChangedMeanwhile` if `seen` is not the newest commit any more or the steps are not the commits after `base`; `WouldOverwrite` if files have changes;
    /// `Conflicts` while something waits. Merges can't be made again this way: `Unknown` says so.
    pub async fn rewrite(
        &self,
        base: Option<&ObjectId>,
        seen: &ObjectId,
        steps: &[Step],
        message: Option<&CommitText>,
        control: &Control,
    ) -> Result<Joined, Failure> {
        let course = Course::begin(self, control).await?;
        let status = course.head_as_seen(Some(seen)).await?;
        nothing_waits(&status)?;
        course.clean_enough(&status).await?;
        let commits = course.between(base, seen).await?;
        let same = commits.len() == steps.len() && steps.iter().map(Step::commit).collect::<HashSet<_>>() == commits.iter().collect();
        if !same || !one_message(steps, message.is_some()) {
            return Err(Failure::new(FailureKind::ChangedMeanwhile));
        }
        for commit in &commits {
            if self.parents(commit).await?.len() > 1 {
                return Err(Failure::with_details(FailureKind::Unknown, format!("{commit} is a merge and can't be made again.")));
            }
        }
        if let Some(base) = base {
            course.bring_files(Some(seen), base).await?;
        }
        course.bring_steps(seen, &commits, false).await?;
        let in_the_way = course.in_the_way_of_steps(&commits, false).await?;
        if !in_the_way.is_empty() {
            return Err(Failure::new(FailureKind::WouldOverwrite(in_the_way)));
        }
        course.go_on()?;

        let mut record = Record::new(&course, Takes::Rewrite).moving(branch_of(&status.head), Some(seen.clone()), None);
        record.follow = true;
        // Without a base git makes a first commit of its own.
        record.other = base.cloned();
        record.message = message.map(CommitText::message);
        let kept = course.keep(record).await?;
        let space = course.space()?;
        let todo = space.path().join("todo");
        std::fs::write(&todo, list(steps)).map_err(|error| of_system(&todo, &error))?;
        let command = course.command("rebase").setting(NO_FOLDER_RENAMES).options(&[
            "--interactive",
            "--empty=keep",
            "--no-autosquash",
            "--no-update-refs",
        ]);
        let command = match base {
            Some(base) => command.value(&Revision::Object(base.clone())),
            None => command.option("--root"),
        };
        let (command, _message) = course.with_message(command, &kept)?;
        // The path goes by a variable, so nothing in it means anything to the shell git starts.
        let command = command.variable("ASYA_TODO", &todo).variable("GIT_SEQUENCE_EDITOR", r#"cat "$ASYA_TODO" >"#);
        let ended = course.hooked(command).await;
        course.settle(kept, ended, OperationKind::Rebase, seen, &[]).await
    }
}

impl Course<'_> {
    /// Gives git the message of a record where it would open an editor. The folder has to live as long as the command.
    pub(super) fn with_message(&self, command: Command, kept: &Kept) -> Result<(Command, Option<TempDir>), Failure> {
        let Some(message) = &kept.record.message else { return Ok((command, None)) };
        let space = self.space()?;
        let file = space.path().join("message");
        std::fs::write(&file, message).map_err(|error| of_system(&file, &error))?;
        // A line that starts with `#` is a line of the user, and what git adds stands below its scissors.
        let command = command.setting("commit.cleanup=scissors").variable("ASYA_MESSAGE", &file).variable("GIT_EDITOR", EDITOR);
        Ok((command.variable("ASYA_DONE", self.repository.layout().git_dir.join("rebase-merge").join("done")), Some(space)))
    }
}

/// Git asks for a message once for each group of joined commits and for each new message, and there is only one to give.
fn one_message(steps: &[Step], given: bool) -> bool {
    let mut questions = 0;
    let mut before: Option<&Step> = None;
    for step in steps {
        questions += match (step, before) {
            (Step::Squash(_), None | Some(Step::Reword(_))) => return false,
            (Step::Squash(_), Some(Step::Pick(_))) | (Step::Reword(_), _) => 1,
            _ => 0,
        };
        before = Some(step);
    }
    questions == usize::from(given)
}

/// The list as `git rebase --interactive` reads it.
fn list(steps: &[Step]) -> String {
    let line = |step: &Step| {
        let word = match step {
            Step::Pick(_) => "pick",
            Step::Squash(_) => "squash",
            Step::Reword(_) => "reword",
        };
        format!("{word} {}\n", step.commit())
    };
    steps.iter().map(line).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn id(digit: &str) -> ObjectId {
        ObjectId::parse(&digit.repeat(40)).unwrap()
    }

    #[test]
    fn there_is_a_message_for_one_question() {
        let (pick, squash, reword) = (|| Step::Pick(id("1")), || Step::Squash(id("2")), || Step::Reword(id("3")));
        for (steps, given, good) in [
            (vec![pick(), pick()], false, true),
            (vec![pick(), pick()], true, false),
            (vec![pick(), squash(), squash(), pick()], true, true),
            (vec![pick(), squash()], false, false),
            (vec![pick(), squash(), pick(), squash()], true, false),
            (vec![squash()], true, false),
            (vec![reword()], true, true),
            (vec![reword(), squash()], true, false),
        ] {
            assert_eq!(one_message(&steps, given), good, "{steps:?}");
        }
    }

    #[test]
    fn the_list_names_whole_ids() {
        let text = list(&[Step::Pick(id("1")), Step::Squash(id("2")), Step::Reword(id("3"))]);
        assert_eq!(text, format!("pick {}\nsquash {}\nreword {}\n", id("1"), id("2"), id("3")));
    }
}
