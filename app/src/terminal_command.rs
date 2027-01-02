//! The command `asya-for-git` for the terminal, where the app puts it there itself: on a Mac.

use asya_for_git_model::{Failure, FailureKind};
use asya_for_git_system::command_line::{self, NotInstalled};

use crate::{
    desk,
    notices::{self, Banner, Kind},
};

/// Whether the menu has it: everywhere else the package brings the command.
pub const OFFERED: bool = command_line::OFFERED;

/// Installs it, or renews it, and says where it is or what to do. It waits for nothing.
pub fn install() {
    desk::spawn(async {
        match command_line::install().await {
            Ok(place) => {
                let text = format!("The command asya-for-git is in {}.", place.parent().unwrap_or(&place).display());
                notices::show(Banner::new(Kind::Done, text));
            }
            Err(error) => {
                tracing::warn!(%error, "the command was not installed");
                match failure(&error) {
                    (title, Some(failure)) => notices::failed(title, &failure, &[]),
                    (title, None) => notices::trouble(title, &error.to_string()),
                }
            }
        }
    });
}

/// The title of its dialog and, where there is a line to copy, the failure that has it in its details.
fn failure(error: &NotInstalled) -> (&'static str, Option<Failure>) {
    match error {
        NotInstalled::NeedsAdministrator { folder, line } => (
            "The command needs an administrator. The line under \"Details\" installs it in a terminal.",
            Some(Failure::with_details(FailureKind::AccessDenied(folder.clone()), line.clone())),
        ),
        _ => ("The command asya-for-git was not installed.", None),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_line_for_the_terminal_can_be_copied() {
        let error = NotInstalled::NeedsAdministrator { folder: "/usr/local/bin".into(), line: "sudo ln".into() };
        let (title, failure) = failure(&error);
        let failure = failure.unwrap();
        assert!(title.contains("Details"));
        assert_eq!((failure.details.as_str(), failure.to_string().contains("/usr/local/bin")), ("sudo ln", true));
        assert!(super::failure(&NotInstalled::NotInPlace).1.is_none());
    }
}
