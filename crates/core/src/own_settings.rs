//! What the user's own configuration of Git says: for the first start and the settings, where no repository has to be open.

use asya_for_git_git::ConfigKey;
use asya_for_git_model::{BranchName, Failure, FailureKind};

use crate::Core;

/// The name of the first branch if nothing else is set, as new repositories get it here.
const USUAL_BRANCH: &str = "main";

/// Name, address and first branch for every repository that says nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OwnSettings {
    /// `user.name`.
    pub name: Option<String>,
    /// `user.email`.
    pub email: Option<String>,
    /// `init.defaultBranch`.
    pub default_branch: Option<String>,
}

fn key(name: &str) -> Result<ConfigKey, Failure> {
    ConfigKey::new(name).map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))
}

/// What can't be written: git reads a value to the end of the line, and takes these signs out of a name without a word.
fn is_wrong(value: &str) -> bool {
    value.contains(|sign: char| sign.is_control() || sign == '<' || sign == '>')
}

impl Core {
    /// What the user's own configuration of Git says.
    ///
    /// # Errors
    /// `GitMissing`, `GitTooOld`, or what `git` says.
    pub async fn own_settings(&self) -> Result<OwnSettings, Failure> {
        let git = self.0.git().await?;
        let (name, email, branch) = (key("user.name")?, key("user.email")?, key("init.defaultBranch")?);
        let (name, email, default_branch) =
            tokio::try_join!(git.global_setting(&name), git.global_setting(&email), git.global_setting(&branch))?;
        Ok(OwnSettings { name, email, default_branch })
    }

    /// Writes what is another than now into the user's own configuration, where every program that uses Git reads it. Empty or none takes a setting out.
    ///
    /// # Errors
    /// `Unknown` with a sentence for a value that Git would not keep as it is; nothing was written then. What `git` says.
    pub async fn set_own_settings(&self, new: OwnSettings) -> Result<(), Failure> {
        let tidy = |value: Option<String>| value.map(|value| value.trim().to_owned()).filter(|value| !value.is_empty());
        let (name, email, branch) = (tidy(new.name), tidy(new.email), tidy(new.default_branch));
        if [&name, &email].into_iter().flatten().any(|value| is_wrong(value)) {
            return Err(Failure::with_details(FailureKind::Unknown, "A name or an address can't have < or > or a line break in it."));
        }
        if branch.as_ref().is_some_and(|branch| BranchName::new(branch.as_str()).is_err()) {
            return Err(Failure::with_details(
                FailureKind::Unknown,
                format!("Git takes no branch with this name. {USUAL_BRANCH} is the usual one."),
            ));
        }
        let (git, before) = (self.0.git().await?, self.own_settings().await?);
        let pairs = [
            (key("user.name")?, name, before.name),
            (key("user.email")?, email, before.email),
            (key("init.defaultBranch")?, branch, before.default_branch),
        ];
        self.written(async move {
            for (key, new, before) in pairs {
                if new != before {
                    git.set_global_setting(&key, new.as_deref()).await?;
                }
            }
            Ok(())
        })
        .await
    }
}
