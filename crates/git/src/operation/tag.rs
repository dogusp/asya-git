//! Tags.
//!
//! *Can lose*: a tag with its message, which is behind an [`Undo`](super::Undo).

use asya_for_git_model::{Failure, FailureKind, ObjectId, RemoteName, TagName};

use super::{Control, Course, Takes, keep::Record};
use crate::Repository;

impl Repository {
    /// Sets a tag at a commit, with a message or without. One with a message is signed if the user's configuration says so.
    ///
    /// # Errors
    /// `Exists` if there is one of this name, `Signing`.
    pub async fn create_tag(&self, name: &TagName, at: &ObjectId, message: Option<&str>, control: &Control) -> Result<(), Failure> {
        let course = Course::begin(self, control).await?;
        let command = course.command("tag");
        let command = match message.filter(|message| !message.trim().is_empty()) {
            Some(message) => command.options(&["--annotate", "--file=-", "--cleanup=whitespace"]).input(message.into()),
            // One that is signed always has a message, and nobody was asked for one.
            None => command.option("--no-sign"),
        };
        command.value(name).value(at).done().await?;
        Ok(())
    }

    /// Deletes a tag here, and at a remote before it if that is wanted.
    ///
    /// # Errors
    /// `NotFound` if there is none, `LeaseLost` if the one at the remote is another one.
    pub async fn delete_tag(&self, name: &TagName, at_remote: Option<&RemoteName>, control: &Control) -> Result<u64, Failure> {
        let course = Course::begin(self, control).await?;
        let tag = course.at(Some(&name.to_ref())).await?.ok_or_else(|| Failure::new(FailureKind::NotFound))?;
        let kept = course.keep(Record::new(&course, Takes::DeleteTag).moving(Some(name.to_ref()), Some(tag.clone()), None)).await?;
        let ended = async {
            if let Some(remote) = at_remote {
                course.delete_at_remote(remote, &name.to_ref(), &tag).await?;
            }
            course.tidy("tag").option("--delete").value(name).done().await
        };
        if let Err(failure) = ended.await {
            course.forget(&kept).await?;
            return Err(failure);
        }
        course.finish(kept).await
    }
}
