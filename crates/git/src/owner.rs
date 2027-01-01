//! Folders that belong to somebody else on this computer. Git opens none of them until the user says so, in their own configuration.

use std::path::Path;

use asya_for_git_model::{Failure, FailureKind};

use crate::{
    Git,
    run::{Folder, Raw},
};

const KEY: &[u8] = b"safe.directory";

/// Whether git would take it for more than this one folder: `/*` at the end stands for all below it, and `*` alone for every folder there is.
fn is_pattern(folder: &Path) -> bool {
    !folder.is_absolute() || folder.file_name().is_none_or(|name| name == "*")
}

impl Git {
    /// Lets git open this one folder although it belongs to somebody else: adds it to `safe.directory` of the user, for every program that uses git. Only on
    /// the user's word. `folder` is the one that `OwnedByOther` names, as it stands there.
    ///
    /// # Errors
    /// `Unknown` for what would stand for more than one folder; if the file can't be written.
    pub async fn trust_folder(&self, folder: &Path) -> Result<(), Failure> {
        if is_pattern(folder) {
            return Err(Failure::with_details(FailureKind::Unknown, "Git can't be told to trust this folder alone."));
        }
        let known = self.command("config").options(&["--global", "-z", "--get-all"]).value(&Raw(KEY)).done_with(&[0, 1]).await?;
        let wanted = folder.as_os_str().as_encoded_bytes();
        if known.stdout.split(|&byte| byte == 0).any(|one| one == wanted) {
            return Ok(());
        }
        self.command("config").writes().options(&["--global", "--add"]).value(&Raw(KEY)).value(&Folder(folder)).done().await?;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_one_whole_folder_is_taken() {
        let root = if cfg!(windows) { "C:/" } else { "/" };
        for bad in ["*", "", "a", "~/a", "%(prefix)/a", root, &format!("{root}*"), &format!("{root}home/*"), &format!("{root}home/*/")] {
            assert!(is_pattern(Path::new(bad)), "{bad}");
        }
        for good in ["srv/boats", "srv/*boats", "srv/*/boats"] {
            assert!(!is_pattern(Path::new(&format!("{root}{good}"))), "{good}");
        }
    }
}
