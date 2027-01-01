//! `ProgramChoice`: the editor or the terminal that things are opened with: one that was found, or a command of the user's own.

use core::pin::Pin;
use std::path::PathBuf;

use asya_for_git_store::{OwnProgram, Program, Settings};
use asya_for_git_system::{editors, programs::Custom, terminals};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{asking::Asking, desk};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QStringList, names, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, current, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, own, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, program, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, arguments, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        type ProgramChoice = super::ProgramChoiceRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut ProgramChoice>);

        /// Looks which ones are there: "editor" or "terminal".
        #[qinvokable]
        fn begin(self: Pin<&mut ProgramChoice>, kind: &QString);

        /// A row of `names`.
        #[qinvokable]
        fn choose(self: Pin<&mut ProgramChoice>, row: i32);

        /// The command of the user's own. It is kept as soon as it can be started.
        #[qinvokable]
        fn set_own(self: Pin<&mut ProgramChoice>, program: &QString, arguments: &QString);
    }

    impl cxx_qt::Threading for ProgramChoice {}
}

const OWN: &str = "A command of your own";

/// Behind [`qobject::ProgramChoice`].
#[derive(Default)]
pub struct ProgramChoiceRust {
    finding: Asking,
    checking: Asking,
    is_terminal: bool,
    /// Those that were found.
    found: Vec<String>,
    /// The first one found, these, and the user's own.
    names: QStringList,
    current: i32,
    own: bool,
    program: QString,
    arguments: QString,
    problem: QString,
}

/// Which row stands for what is chosen. None: it was found once and is not there any more.
fn row(choice: Option<&Program>, found: &[String]) -> Option<usize> {
    match choice {
        None => Some(0),
        Some(Program::Found(name)) => found.iter().position(|known| known == name).map(|place| place + 1),
        Some(Program::Own(_)) => Some(found.len() + 1),
    }
}

impl ProgramChoiceRust {
    fn chosen(&self, settings: &Settings) -> Option<Program> {
        let all = &settings.integrations;
        if self.is_terminal { all.terminal.clone() } else { all.editor.clone() }
    }

    fn keep(&self, choice: Option<Program>) {
        let is_terminal = self.is_terminal;
        desk::change_settings(|settings| {
            let all = &mut settings.integrations;
            *(if is_terminal { &mut all.terminal } else { &mut all.editor }) = choice;
        });
    }

    fn show(&mut self) {
        let choice = self.chosen(&desk::settings());
        let first = if self.is_terminal { "The system's own" } else { "The first one found" };
        let first = self.found.first().map_or_else(|| "None was found".to_owned(), |name| format!("{first} ({name})"));
        self.names = texts(std::iter::once(first.as_str()).chain(self.found.iter().map(String::as_str)).chain([OWN]));
        self.own = matches!(choice, Some(Program::Own(_)));
        let row = row(choice.as_ref(), &self.found);
        self.current = row.and_then(|row| i32::try_from(row).ok()).unwrap_or(-1);
        self.problem = match &choice {
            Some(Program::Found(name)) if row.is_none() => {
                QString::from(&format!("{name} is not on this computer any more. Choose another one."))
            }
            _ => QString::default(),
        };
        if let Some(Program::Own(own)) = choice {
            self.program = QString::from(&own.program.display().to_string());
            self.arguments = QString::from(&own.arguments);
        }
    }
}

impl qobject::ProgramChoice {
    fn begin(mut self: Pin<&mut Self>, kind: &QString) {
        let is_terminal = kind.to_string() == "terminal";
        self.as_mut().rust_mut().is_terminal = is_terminal;
        let thread = self.qt_thread();
        let question = async move {
            if is_terminal {
                terminals::find().await.into_iter().map(|terminal| terminal.name).collect::<Vec<_>>()
            } else {
                editors::find().await.into_iter().map(|editor| editor.name).collect()
            }
        };
        self.rust_mut().finding.ask(thread, question, |mut object, found| {
            {
                let mut this = object.as_mut().rust_mut();
                this.found = found;
                this.show();
            }
            object.shown_changed();
        });
    }

    fn choose(mut self: Pin<&mut Self>, row: i32) {
        let Ok(row) = usize::try_from(row) else { return };
        self.as_mut().rust_mut().checking.forget();
        if row > self.found.len() {
            // Nothing is kept until the command is there.
            let mut this = self.as_mut().rust_mut();
            this.own = true;
            this.current = i32::try_from(row).unwrap_or(-1);
            this.problem = QString::default();
            if this.arguments.is_empty() {
                this.arguments = QString::from("%TARGET_PATH%");
            }
        } else {
            let choice = row.checked_sub(1).and_then(|place| self.found.get(place)).map(|name| Program::Found(name.clone()));
            self.keep(choice);
            self.as_mut().rust_mut().show();
        }
        self.shown_changed();
    }

    fn set_own(mut self: Pin<&mut Self>, program: &QString, arguments: &QString) {
        {
            let mut this = self.as_mut().rust_mut();
            (this.program, this.arguments) = (program.clone(), arguments.clone());
        }
        let (program, arguments) = (PathBuf::from(program.to_string().trim()), arguments.to_string());
        let thread = self.qt_thread();
        let question = async move {
            let custom = Custom { program: program.clone(), arguments: arguments.clone() };
            let answer = tokio::task::spawn_blocking(move || custom.check().map_err(|error| error.to_string())).await;
            answer.unwrap_or_else(|error| Err(error.to_string())).map(|()| OwnProgram::new(program, arguments))
        };
        self.rust_mut().checking.ask(thread, question, |mut object, answer| {
            let problem = match answer {
                Ok(own) => {
                    object.keep(Some(Program::Own(own)));
                    String::new()
                }
                Err(problem) => format!("This is not kept yet: {problem}."),
            };
            object.as_mut().rust_mut().problem = QString::from(&problem);
            object.shown_changed();
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_row_is_that_of_the_choice() {
        let found = ["Kate".to_owned(), "Zed".to_owned()];
        assert_eq!(row(None, &found), Some(0));
        assert_eq!(row(Some(&Program::Found("Zed".into())), &found), Some(2));
        assert_eq!(row(Some(&Program::Found("Gone".into())), &found), None);
        assert_eq!(row(Some(&Program::Own(OwnProgram::new("/bin/ed", ""))), &found), Some(3));
    }
}
