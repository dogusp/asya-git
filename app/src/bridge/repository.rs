//! `Repository`: the repository that is open, for all screens (`open.rs` says how they use it), and what has to be agreed to before one opens.

use core::pin::Pin;

use asya_for_git_core::{Event, Program, Starts};
use asya_for_git_model::RepositoryId;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    at_service,
    desk::{self, News},
    listed::{self, Outside, name},
    open::{self, Page, Question},
    shown,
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
        #[qml_singleton]
        #[qproperty(QString, page, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, shown, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, key, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, folder, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, coming, READ, NOTIFY = shown_changed)]
        #[qproperty(i32, question, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, question_folder, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, question_of_owner, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, question_programs, READ, NOTIFY = shown_changed)]
        type Repository = super::RepositoryRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut Repository>);

        /// The window is to open this dialog, with this text in its property `start`.
        #[qsignal]
        fn wanted(self: Pin<&mut Repository>, dialog: &QString, text: &QString);

        /// The user agrees to the question with this number, or not.
        #[qinvokable]
        fn answer(self: &Repository, number: i32, agrees: bool);

        /// Opens the repository with this key.
        #[qinvokable]
        fn open(self: &Repository, key: &QString);

        /// The name of any repository of the list, and its folder.
        #[qinvokable]
        fn name_of(self: &Repository, key: &QString) -> QString;
        #[qinvokable]
        fn folder_of(self: &Repository, key: &QString) -> QString;
        /// From where it can be cloned again. Empty if nobody knows.
        #[qinvokable]
        fn address_of(self: &Repository, key: &QString) -> QString;

        /// Takes one from the list after a question, if the settings want one.
        #[qinvokable]
        fn remove_asking(self: &Repository, key: &QString);

        /// Takes one from the list, and with `trash` moves its folder to the trash.
        #[qinvokable]
        fn remove(self: &Repository, key: &QString, trash: bool);

        /// Gives one another name in this app; an empty one gives it that of its folder again.
        #[qinvokable]
        fn rename(self: &Repository, key: &QString, name: &QString);

        /// Shows the folder of one in another program: "editor", "terminal" or "files".
        #[qinvokable]
        fn show_outside(self: &Repository, key: &QString, program: &QString);

        /// Why one of the list has no page at a service. Empty if it can have one.
        #[qinvokable]
        fn why_no_page(self: &Repository, key: &QString) -> QString;

        /// Opens its page at its service in the browser.
        #[qinvokable]
        fn show_page(self: &Repository, key: &QString);

        /// Has the window open one of its dialogs, with this text in it.
        #[qinvokable]
        fn want(self: Pin<&mut Repository>, dialog: &QString, text: &QString);

        /// The welcome is over.
        #[qinvokable]
        fn end_welcome(self: &Repository);

        /// Whether the user sees the window.
        #[qinvokable]
        fn set_seen(self: &Repository, is_seen: bool);

        /// Whether the user works in the window.
        #[qinvokable]
        fn set_active(self: &Repository, is_active: bool);
    }

    impl cxx_qt::Threading for Repository {}
    impl cxx_qt::Initialize for Repository {}
}

/// Behind [`qobject::Repository`].
#[derive(Default)]
pub struct RepositoryRust {
    /// "welcome", "begin", "choose" or "repository".
    page: QString,
    shown: bool,
    /// Its number in the list, as text.
    key: QString,
    name: QString,
    folder: QString,
    /// The name of the one that is being opened. Empty if none is.
    coming: QString,
    /// The number of what has to be agreed to, 0 for nothing. What `question…` says belongs to it.
    question: i32,
    question_folder: QString,
    question_of_owner: bool,
    question_programs: QStringList,
}

/// One line for what a repository would start or loosen. The words in it are the repository's own, so each has its place.
fn line(program: &Program) -> String {
    let line = match &program.starts {
        Starts::Setting { key, value, .. } => format!("The setting {key} starts: {value}"),
        Starts::Loosens { key, value } => format!("The setting {key} changes who is believed: {value}"),
        Starts::Sends { remote, addresses } => format!("A push to {remote} goes to all of these: {}", addresses.join(", ")),
        Starts::Hook { file, .. } => format!("The hook {}", file.display()),
        Starts::Rebase { command, .. } => format!("The rebase that waits starts: {command}"),
        Starts::Files { root } => format!("Its files are in another folder: {}", root.display()),
    };
    let line = match &program.submodule {
        Some(path) => format!("In the submodule {path}: {line}"),
        None => line,
    };
    // One of them stays one line, so that none can look like two, or like another.
    shown::whole(&line)
}

impl RepositoryRust {
    fn now() -> Self {
        let repo = open::repo();
        let text = |text: Option<String>| text.map(|text| QString::from(&text)).unwrap_or_default();
        let (number, question) = open::question().map_or((0, None), |(number, question)| (number, Some(question)));
        let programs: Vec<_> = match &question {
            Some(Question::Programs(question, _)) => question.programs.iter().map(line).collect(),
            _ => Vec::new(),
        };
        let question_folder = question.as_ref().map(|question| match question {
            Question::Programs(question, _) => question.folder.display().to_string(),
            Question::Owner(folder, _) => folder.display().to_string(),
        });
        Self {
            page: QString::from(match open::page() {
                Page::Welcome => "welcome",
                Page::Begin => "begin",
                Page::Choose => "choose",
                Page::Repository => "repository",
            }),
            shown: repo.is_some(),
            key: text(repo.as_ref().map(|repo| repo.id().0.to_string())),
            name: text(repo.as_ref().map(|repo| name(repo.id()))),
            folder: text(repo.as_ref().map(|repo| repo.folder().display().to_string())),
            coming: text(open::coming().map(name)),
            question: number,
            question_folder: text(question_folder),
            question_of_owner: matches!(question, Some(Question::Owner(..))),
            question_programs: texts(programs.iter().map(String::as_str)),
        }
    }
}

/// Does something with the repository of this key, if there is one.
fn with(key: &QString, what: impl FnOnce(RepositoryId)) {
    if let Some(id) = listed::id(&key.to_string()) {
        what(id);
    }
}

impl qobject::Repository {
    fn answer(&self, number: i32, agrees: bool) {
        open::answer(number, agrees);
    }

    fn open(&self, key: &QString) {
        with(key, open::open);
    }

    fn name_of(&self, key: &QString) -> QString {
        listed::id(&key.to_string()).map(|id| QString::from(&name(id))).unwrap_or_default()
    }

    fn folder_of(&self, key: &QString) -> QString {
        let folder = listed::id(&key.to_string()).and_then(listed::folder);
        folder.map(|folder| QString::from(&folder.display().to_string())).unwrap_or_default()
    }

    fn address_of(&self, key: &QString) -> QString {
        listed::id(&key.to_string()).map(|id| QString::from(&listed::address(id))).unwrap_or_default()
    }

    fn remove_asking(&self, key: &QString) {
        with(key, listed::remove_asking);
    }

    fn remove(&self, key: &QString, trash: bool) {
        with(key, if trash { listed::trash } else { listed::remove });
    }

    fn rename(&self, key: &QString, name: &QString) {
        with(key, |id| {
            if let Some(core) = open::core() {
                core.rename(id, Some(&name.to_string()));
            }
        });
    }

    fn show_outside(&self, key: &QString, program: &QString) {
        let program = match program.to_string().as_str() {
            "editor" => Outside::Editor,
            "terminal" => Outside::Terminal,
            _ => Outside::Files,
        };
        with(key, |id| listed::show_outside(id, program));
    }

    fn why_no_page(&self, key: &QString) -> QString {
        listed::id(&key.to_string()).map(|id| QString::from(listed::why_no_page(id))).unwrap_or_default()
    }

    fn show_page(&self, key: &QString) {
        with(key, at_service::show_repository);
    }

    fn want(self: Pin<&mut Self>, dialog: &QString, text: &QString) {
        self.wanted(dialog, text);
    }

    fn end_welcome(&self) {
        open::end_welcome();
    }

    fn set_active(&self, is_active: bool) {
        open::set_active(is_active);
    }

    fn set_seen(&self, is_seen: bool) {
        open::set_seen(is_seen);
    }

    fn look_again(mut self: Pin<&mut Self>) {
        *self.as_mut().rust_mut() = RepositoryRust::now();
        self.shown_changed();
    }

    fn pass_on(mut self: Pin<&mut Self>) {
        for want in open::take_wanted() {
            self.as_mut().wanted(&QString::from(want.dialog), &QString::from(&want.text));
        }
    }
}

impl cxx_qt::Initialize for qobject::Repository {
    fn initialize(self: Pin<&mut Self>) {
        let thread = self.qt_thread();
        desk::news().listen(self.qt_thread(), |object, news| match news {
            News::Repository => object.look_again(),
            News::Wanted => object.pass_on(),
            _ => {}
        });
        // It may have been renamed.
        open::events().listen(self.qt_thread(), |object, event| {
            // The list tells of itself often, while it is looked through.
            let is_other = || {
                RepositoryRust::now().page != object.page || open::repo().is_some_and(|repo| QString::from(&name(repo.id())) != object.name)
            };
            if event == Event::List && is_other() {
                object.look_again();
            }
        });
        // What changed between the first look and now, nobody told.
        self.look_again();
        // Asked for before this was here. QML hears it once it is there itself; if the window is gone already, nobody wants it.
        let _ = thread.queue(qobject::Repository::pass_on);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_program_has_a_line_that_names_it() {
        let line = |starts| line(&Program { submodule: None, starts });
        let setting = Starts::Setting { key: "core.fsmonitor".into(), value: "./look".into(), scripts: Vec::new() };
        assert_eq!(line(setting), "The setting core.fsmonitor starts: ./look");
        let loosens = Starts::Loosens { key: "http.sslverify".into(), value: "false".into() };
        assert_eq!(line(loosens), "The setting http.sslverify changes who is believed: false");
        let hook = Starts::Hook { file: "/boats/lamp/.git/hooks/pre-commit".into(), content: String::new() };
        assert_eq!(line(hook), "The hook /boats/lamp/.git/hooks/pre-commit");
        let rebase = Starts::Rebase { command: "make".into(), scripts: Vec::new() };
        assert_eq!(line(rebase), "The rebase that waits starts: make");
        assert_eq!(line(Starts::Files { root: "/".into() }), "Its files are in another folder: /");
        let sends = Starts::Sends { remote: "origin".into(), addresses: vec!["https://a".into(), "https://b".into()] };
        assert_eq!(line(sends), "A push to origin goes to all of these: https://a, https://b");
        let two = Starts::Setting { key: "core.fsmonitor".into(), value: "x\nThe hook y".into(), scripts: Vec::new() };
        assert_eq!(line(two), "The setting core.fsmonitor starts: x\\u{a}The hook y", "one stays one line");
    }
}
