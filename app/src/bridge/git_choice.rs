//! `GitChoice`: which `git` the app runs, and the name of the first branch in new repositories.

use core::pin::Pin;

use asya_for_git_core::{Git, Install, OwnSettings};
use asya_for_git_model::Failure;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::QString;

use crate::{adding, asking, asking::Asking, desk, open, signing};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, program, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, version, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, chosen, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, branch, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, branch_problem, READ, NOTIFY = shown_changed)]
        type GitChoice = super::GitChoiceRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut GitChoice>);

        /// The program that was chosen is a Git that the app can use, and is used from now on.
        #[qsignal]
        fn taken(self: Pin<&mut GitChoice>);

        /// Asks which one runs, and what it says of new repositories.
        #[qinvokable]
        fn look(self: Pin<&mut GitChoice>);

        /// Tries this program, and uses it if it is a Git that is new enough. Empty: the usual one again.
        #[qinvokable]
        fn choose(self: Pin<&mut GitChoice>, program: &QString);

        /// How the first branch of a new repository is called. Empty: as Git calls it.
        #[qinvokable]
        fn set_branch(self: Pin<&mut GitChoice>, name: &QString);
    }

    impl cxx_qt::Threading for GitChoice {}
}

/// Behind [`qobject::GitChoice`].
#[derive(Default)]
pub struct GitChoiceRust {
    asking: Asking,
    program: QString,
    version: QString,
    /// The user chose it.
    chosen: bool,
    busy: bool,
    problem: QString,
    branch: QString,
    branch_problem: QString,
}

impl qobject::GitChoice {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut GitChoiceRust)) {
        change(&mut self.as_mut().rust_mut());
        self.shown_changed();
    }

    fn look(mut self: Pin<&mut Self>) {
        let Some(core) = open::core() else { return };
        self.as_mut().change(|object| object.busy = true);
        let thread = self.qt_thread();
        let question = async move {
            let git = core.look_for_git_again().await?;
            Ok((git.program().display().to_string(), git.version().to_string(), core.own_settings().await?))
        };
        self.rust_mut().asking.ask(thread, question, |object, answer: Result<(String, String, OwnSettings), Failure>| {
            object.change(|object| {
                object.busy = false;
                let choice = desk::settings().git.program.clone();
                object.chosen = choice.is_some();
                match answer {
                    Ok((program, version, own)) => {
                        (object.program, object.version) = (QString::from(&program), QString::from(&version));
                        object.branch = QString::from(&own.default_branch.unwrap_or_default());
                        object.problem = QString::default();
                    }
                    Err(failure) => {
                        object.program = choice.map(|program| QString::from(&program.display().to_string())).unwrap_or_default();
                        object.version = QString::default();
                        object.problem = QString::from(&signing::sentence(&failure));
                    }
                }
            });
        });
    }

    fn choose(mut self: Pin<&mut Self>, program: &QString) {
        let typed = program.to_string();
        let program = if typed.trim().is_empty() {
            None
        } else {
            match adding::folder(&typed) {
                Ok(program) => Some(program),
                Err(_) => {
                    return self.change(|object| object.problem = QString::from("Choose the program by its whole path."));
                }
            }
        };
        self.as_mut().change(|object| {
            object.busy = true;
            object.problem = QString::default();
        });
        let thread = self.qt_thread();
        let question = async move {
            // It is tried before it is kept: with one that is none, nothing would work.
            if program.is_some() {
                Git::find(Install { program: program.clone(), ..Install::default() }).await?;
            }
            Ok(program)
        };
        self.rust_mut().asking.ask(thread, question, |mut object, answer: Result<_, Failure>| match answer {
            Ok(program) => {
                desk::change_settings(|settings| settings.git.program = program);
                object.as_mut().look();
                object.taken();
            }
            Err(failure) => object.change(|object| {
                object.busy = false;
                object.problem = QString::from(&format!("This one is not used. {}", signing::sentence(&failure)));
            }),
        });
    }

    fn set_branch(mut self: Pin<&mut Self>, name: &QString) {
        let Some(core) = open::core().filter(|_| *name != self.branch) else { return };
        let wanted = Some(name.to_string()).filter(|name| !name.trim().is_empty());
        self.as_mut().change(|object| {
            object.branch = name.clone();
            object.branch_problem = QString::default();
        });
        let save = move |_| async move {
            let own = core.own_settings().await?;
            core.set_own_settings(OwnSettings { default_branch: wanted, ..own }).await
        };
        asking::work("Saving the name of first branches", self.qt_thread(), save, |object, answer: Result<(), Failure>| {
            object.change(|object| {
                object.branch_problem = answer.err().map(|failure| QString::from(&signing::sentence(&failure))).unwrap_or_default();
            });
        });
    }
}
