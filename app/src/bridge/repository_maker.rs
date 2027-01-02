//! `RepositoryMaker`: behind the dialog that creates a repository.

use core::pin::Pin;
use std::{path::PathBuf, time::SystemTime};

use asya_for_git_core::Added;
use asya_for_git_model::{Failure, FailureKind};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::{repository_finder::told, values::texts};
use crate::{
    adding::{self, Form, IGNORES, LICENCES},
    asked, asking,
    notices::{self, Banner, Kind},
    open,
};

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
        #[qproperty(QStringList, ignores, READ, CONSTANT)]
        #[qproperty(QStringList, licences, READ, CONSTANT)]
        #[qproperty(QString, start_name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, start_folder, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, folder_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, existing, READ, NOTIFY = shown_changed)]
        type RepositoryMaker = super::RepositoryMakerRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut RepositoryMaker>);

        /// It is there and being opened.
        #[qsignal]
        fn finished(self: Pin<&mut RepositoryMaker>);

        /// The folder that a repository of this name gets below `parent`. Empty while one of them says nothing.
        #[qinvokable]
        fn target(self: &RepositoryMaker, name: &QString, parent: &QString) -> QString;

        /// Creates it. `ignore` and `licence` are places in the lists.
        #[qinvokable]
        fn create(
            self: Pin<&mut RepositoryMaker>,
            name: &QString,
            description: &QString,
            parent: &QString,
            readme: bool,
            ignore: i32,
            licence: i32,
        );

        /// Begins with a folder that is there and is to become a repository: it is used exactly as it is. `startName` and `startFolder` are its parts.
        #[qinvokable]
        fn begin(self: Pin<&mut RepositoryMaker>, folder: &QString);

        /// Something else was typed: what was wrong is said no more.
        #[qinvokable]
        fn forget(self: Pin<&mut RepositoryMaker>);
    }

    impl cxx_qt::Threading for RepositoryMaker {}
}

/// Behind [`qobject::RepositoryMaker`].
pub struct RepositoryMakerRust {
    ignores: QStringList,
    licences: QStringList,
    busy: bool,
    problem: QString,
    name_problem: QString,
    folder_problem: QString,
    /// The folder is a repository already, which can be added.
    existing: QString,
    /// The folder that is to become one, with its name and its place. Without one the place is the usual one.
    start: Option<PathBuf>,
    start_name: QString,
    start_folder: QString,
}

impl Default for RepositoryMakerRust {
    fn default() -> Self {
        Self {
            ignores: texts(IGNORES.iter().map(|(name, _)| *name)),
            licences: texts(LICENCES.iter().map(|(name, _)| *name)),
            busy: false,
            problem: QString::default(),
            name_problem: QString::default(),
            folder_problem: QString::default(),
            existing: QString::default(),
            start: None,
            start_name: QString::default(),
            start_folder: QString::from(&adding::usual_folder()),
        }
    }
}

impl qobject::RepositoryMaker {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut RepositoryMakerRust)) {
        {
            let mut object = self.as_mut().rust_mut();
            object.problem = QString::default();
            object.name_problem = QString::default();
            object.folder_problem = QString::default();
            object.existing = QString::default();
            change(&mut object);
        }
        self.shown_changed();
    }

    fn forget(self: Pin<&mut Self>) {
        self.change(|_| {});
    }

    fn begin(self: Pin<&mut Self>, folder: &QString) {
        let Ok(folder) = adding::folder(&folder.to_string()) else { return };
        let Some((name, place)) = adding::name_and_place(&folder) else { return };
        self.change(|object| {
            object.start = Some(folder);
            object.start_name = QString::from(&name);
            object.start_folder = QString::from(&place);
        });
    }

    fn target(&self, name: &QString, parent: &QString) -> QString {
        let form = adding::folder(&parent.to_string()).map(|parent| Form {
            name: name.to_string(),
            parent,
            existing: self.start.clone(),
            ..Form::default()
        });
        match form {
            Ok(form) if form.has_name() => QString::from(&form.folder().display().to_string()),
            _ => QString::default(),
        }
    }

    fn create(mut self: Pin<&mut Self>, name: &QString, description: &QString, parent: &QString, readme: bool, ignore: i32, licence: i32) {
        let Some(core) = open::core().filter(|_| !self.busy) else { return };
        let name = name.to_string();
        let parent = adding::folder(&parent.to_string());
        let existing = self.start.clone();
        let parent_or_none = parent.clone().unwrap_or_default();
        let has_name = Form { name: name.clone(), parent: parent_or_none, existing: existing.clone(), ..Form::default() }.has_name();
        let (true, Ok(parent)) = (has_name, &parent) else {
            return self.change(|object| {
                if !has_name {
                    object.name_problem = QString::from("Give the repository a name of letters or digits.");
                }
                if let Err(problem) = &parent {
                    object.folder_problem = QString::from(problem);
                }
            });
        };
        let place = |place: i32| usize::try_from(place).unwrap_or_default();
        let form = Form {
            name,
            description: description.to_string(),
            parent: parent.clone(),
            has_readme: readme,
            ignore: place(ignore),
            licence: place(licence),
            existing,
        };
        self.as_mut().change(|object| object.busy = true);
        let words = format!("Creating {}", form.name);
        let folder = form.folder().display().to_string();
        let create = move |stop| async move {
            let owner = core.own_settings().await?.name;
            let request = form.request(owner.as_deref().unwrap_or("the authors"), adding::year(SystemTime::now()));
            core.create(request, stop).await
        };
        asking::work(words, self.qt_thread(), create, move |mut object, answer: Result<Added, Failure>| {
            object.as_mut().change(|object| {
                object.busy = false;
                match &answer {
                    Err(failure) if matches!(failure.kind, FailureKind::Exists(_)) => {
                        object.problem = QString::from("There is a repository in this folder already.");
                        object.existing = QString::from(&folder);
                    }
                    Err(failure) if failure.kind != FailureKind::Cancelled => object.problem = QString::from(&told(failure)),
                    _ => {}
                }
            });
            if let Ok(Added { id, note }) = answer {
                open::open(id);
                if let Some(note) = note {
                    let why = note.failure.as_ref().map(|failure| format!(" {}", asked::of_failure(failure))).unwrap_or_default();
                    notices::show(Banner::new(Kind::Warning, format!("{}{why}", note.text)));
                }
                object.finished();
            }
        });
    }
}
