//! Opening what a repository has in the user's other programs: editor, terminal, file manager, browser.

use std::path::Path;

use asya_for_git_model::{Failure, FailureKind};
use asya_for_git_store::{OwnProgram, Program};
use asya_for_git_system::{
    editors,
    open::{self, Opened},
    programs::{Custom, StartError},
    terminals,
};

use crate::Core;

/// Nothing of the file's own text is in it, but maybe its path.
fn not_opened(error: &impl ToString) -> Failure {
    Failure::with_details(FailureKind::Unknown, error.to_string())
}

fn custom(own: &OwnProgram) -> Custom {
    Custom { program: own.program.clone(), arguments: own.arguments.clone() }
}

/// None of the kind is on this computer: the settings take a command of the user's own.
fn none_found(what: &str) -> Failure {
    Failure::with_details(FailureKind::Unknown, format!("No {what} was found on this computer. Choose one in the settings."))
}

impl Core {
    /// Opens a repository or a file in the editor of the settings, or in the one with this name: "Open in another editor".
    ///
    /// # Errors
    /// The sentence is in the details: none is there, it did not start, or the file is gone.
    pub async fn open_in_editor(&self, target: &Path, other: Option<&str>) -> Result<(), Failure> {
        let choice = self.0.parts.store.settings().integrations.editor.clone();
        let choice = other.map(|name| Program::Found(name.to_owned())).or(choice);
        if let Some(Program::Own(own)) = &choice {
            return custom(own).open(target).await.map_err(|error| not_opened(&error));
        }
        let all = editors::find().await;
        let editor = match &choice {
            Some(Program::Found(name)) => all.into_iter().find(|editor| editor.name == *name),
            _ => all.into_iter().next(),
        };
        editor.ok_or_else(|| none_found("editor"))?.open(target).await.map_err(|error| not_opened(&error))
    }

    /// Opens a folder in the terminal of the settings.
    ///
    /// # Errors
    /// As in [`Core::open_in_editor`].
    pub async fn open_in_terminal(&self, folder: &Path) -> Result<(), Failure> {
        let choice = self.0.parts.store.settings().integrations.terminal.clone();
        if let Some(Program::Own(own)) = &choice {
            return custom(own).open(folder).await.map_err(|error: StartError| not_opened(&error));
        }
        let all = terminals::find().await;
        let terminal = match &choice {
            Some(Program::Found(name)) => all.into_iter().find(|terminal| terminal.name == *name),
            _ => all.into_iter().next(),
        };
        terminal.ok_or_else(|| none_found("terminal"))?.open(folder).await.map_err(|error| not_opened(&error))
    }

    /// Shows a file or folder in the file manager. `activation` is the token of the desktop with which that may come to the front.
    ///
    /// # Errors
    /// As in [`Core::open_in_editor`].
    pub async fn show_in_folder(&self, path: &Path, activation: Option<&str>) -> Result<(), Failure> {
        open::show(path, activation).await.map_err(|error| not_opened(&error))
    }

    /// Opens a folder in the file manager.
    ///
    /// # Errors
    /// As in [`Core::open_in_editor`].
    pub async fn open_folder(&self, folder: &Path, activation: Option<&str>) -> Result<(), Failure> {
        open::folder(folder, activation).await.map_err(|error| not_opened(&error))
    }

    /// Opens a file with the program the user has for it. One that would run is shown in its folder instead, which is false.
    ///
    /// # Errors
    /// As in [`Core::open_in_editor`].
    pub async fn open_file(&self, path: &Path, activation: Option<&str>) -> Result<bool, Failure> {
        open::file(path, activation).await.map(|opened| opened == Opened::Opened).map_err(|error| not_opened(&error))
    }

    /// Opens a page in the browser. Only addresses that begin with `https://` are opened.
    ///
    /// # Errors
    /// As in [`Core::open_in_editor`].
    pub async fn open_page(&self, address: &str, activation: Option<&str>) -> Result<(), Failure> {
        open::link(address, activation).await.map_err(|error| not_opened(&error))
    }
}
