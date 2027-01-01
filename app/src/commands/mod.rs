//! Everything the app can be told to do from a menu or by a key: one table for the menu bar, the menus of rows, and the keyboard
//! (docs/DESIGN.md §9). It says what a command is called, its keys, and whether it makes sense now, and if not, why.
//!
//! Who does a command registers with [`crate::desk::handle_command`] and says with [`crate::desk::set_commands`] when it can be used. One that
//! nobody does is disabled and says so; a test keeps that from happening.

mod frame;
mod list;
mod repositories;

use std::sync::Arc;

pub(crate) use self::frame::{EditorFacts, editor, of_the_frame, pane_commands};
use self::list::Needs;
pub use self::list::{Command, CommandId, Menu};
use crate::system::System;

/// Who does a command.
#[derive(Clone)]
pub enum Handler {
    /// This does. It is called on Qt's thread and must not take long.
    Does(Arc<dyn Fn() + Send + Sync>),
    /// The window: QML hears it as `Commands.asked(name)` and opens something, or gives it to the field with the keyboard.
    Window,
}

impl Handler {
    /// From a function.
    pub fn does(what: impl Fn() + Send + Sync + 'static) -> Self {
        Self::Does(Arc::new(what))
    }
}

/// How a command stands now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct State {
    /// Why it can't be used. None if it can.
    reason: Option<String>,
    title: Option<&'static str>,
    subject: String,
    mark: Option<bool>,
}

impl State {
    /// It can be used.
    #[must_use]
    pub const fn on() -> Self {
        Self { reason: None, title: None, subject: String::new(), mark: None }
    }

    /// It makes no sense now, for this reason: a short sentence without a full stop, which the menu shows.
    #[must_use]
    pub fn off(reason: impl Into<String>) -> Self {
        Self { reason: Some(reason.into()), ..Self::on() }
    }

    /// With other words than the table's: "Hide stashed changes". They are ours alone; a name from a repository is a [`State::about`].
    #[must_use]
    pub fn titled(self, title: &'static str) -> Self {
        Self { title: Some(title), ..self }
    }

    /// With a name after its words, "Update from **main**". It is shown as it is, whatever it has in it.
    #[must_use]
    pub fn about(self, subject: impl Into<String>) -> Self {
        Self { subject: subject.into(), ..self }
    }

    /// It is on or off, and has a mark in the menu.
    #[must_use]
    pub fn marked(self, is_marked: bool) -> Self {
        Self { mark: Some(is_marked), ..self }
    }

    /// Whether it can be used.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        self.reason.is_none()
    }
}

/// What a menu shows of a command.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Shown {
    pub(crate) text: &'static str,
    pub(crate) subject: String,
    pub(crate) keys: &'static str,
    pub(crate) is_on: bool,
    pub(crate) reason: String,
    pub(crate) mark: Option<bool>,
}

struct Entry {
    state: State,
    handler: Option<Handler>,
}

/// The commands with their states and handlers.
pub(crate) struct Table(Vec<Entry>);

impl Table {
    /// Nobody does anything yet.
    pub(crate) fn new() -> Self {
        let begin = |command: &Command| match command.needs {
            Needs::Nothing => State::on(),
            Needs::Repository => State::off("Open a repository first"),
        };
        Self(CommandId::ALL.iter().map(|id| Entry { state: begin(id.command()), handler: None }).collect())
    }

    /// `CommandId::ALL` is in the order of the numbers, which a test looks after.
    fn entry(&self, id: CommandId) -> &Entry {
        &self.0[id as usize]
    }

    pub(crate) fn handle(&mut self, id: CommandId, handler: Handler) {
        self.0[id as usize].handler = Some(handler);
    }

    /// Whether anything is another than before.
    pub(crate) fn set(&mut self, id: CommandId, state: State) -> bool {
        let known = &mut self.0[id as usize].state;
        let is_other = *known != state;
        *known = state;
        is_other
    }

    pub(crate) fn shown(&self, id: CommandId, system: System) -> Shown {
        let Entry { state, handler } = self.entry(id);
        let command = id.command();
        Shown {
            text: state.title.unwrap_or_else(|| command.title(system)),
            subject: state.subject.clone(),
            keys: command.keys(system),
            is_on: handler.is_some() && state.is_on(),
            reason: match handler {
                None => "Not in this version yet".to_owned(),
                Some(_) => state.reason.clone().unwrap_or_default(),
            },
            mark: state.mark,
        }
    }

    /// Who does it, if it can be used now.
    pub(crate) fn handler(&self, id: CommandId) -> Option<&Handler> {
        let entry = self.entry(id);
        entry.handler.as_ref().filter(|_| entry.state.is_on())
    }

    /// What nobody does yet.
    #[cfg(test)]
    pub(crate) fn without_handler(&self) -> Vec<CommandId> {
        CommandId::ALL.iter().copied().filter(|id| self.entry(*id).handler.is_none()).collect()
    }
}

#[cfg(test)]
mod tests {
    use std::{
        collections::HashSet,
        sync::atomic::{AtomicBool, Ordering},
    };

    use super::*;

    const SYSTEMS: [System; 3] = [System::Linux, System::Windows, System::Mac];

    #[test]
    fn every_command_is_in_its_place_and_has_one_name() {
        for (number, id) in CommandId::ALL.iter().enumerate() {
            assert_eq!(*id as usize, number);
            assert_eq!(CommandId::named(id.command().name), Some(*id));
        }
        assert_eq!(CommandId::named("format-disk"), None);
        let names: HashSet<_> = CommandId::ALL.iter().map(|id| id.command().name).collect();
        assert_eq!(names.len(), CommandId::ALL.len());
    }

    #[test]
    fn no_two_commands_have_the_same_keys() {
        for system in SYSTEMS {
            let mut seen = HashSet::new();
            for id in CommandId::ALL {
                for keys in id.command().all_keys(system) {
                    assert!(seen.insert(keys), "{keys} is there twice on {system:?}");
                }
            }
        }
    }

    /// Cmd+H hides a program and Cmd+Backtick goes to its next window, on every Mac.
    #[test]
    fn a_macs_own_keys_stay_its_own() {
        for id in CommandId::ALL {
            for keys in id.command().all_keys(System::Mac) {
                assert!(!["Ctrl+H", "Ctrl+M", "Ctrl+`", "Ctrl+Alt+H", "Ctrl+Tab"].contains(&keys), "{id:?}");
            }
        }
    }

    /// Qt puts entries that begin with these words into the app's own menu on a Mac (`qcocoamenuitem.mm`), wherever they stand.
    #[test]
    fn only_the_right_entries_go_to_the_macs_own_menu() {
        for id in CommandId::ALL {
            let title = id.command().title(System::Mac).to_lowercase();
            let is_taken = title.starts_with("about")
                || title.ends_with("about")
                || ["config", "preference", "options", "setting", "setup", "quit", "exit"].iter().any(|word| title.starts_with(word));
            assert_eq!(is_taken, [CommandId::Settings, CommandId::Exit, CommandId::About].contains(id), "{title}");
        }
    }

    #[test]
    fn the_design_has_the_same_keys() {
        let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/DESIGN.md")).unwrap();
        let section = design.split("## 9. Menus and shortcuts").nth(1).unwrap().split("## 10.").next().unwrap();
        for (menu, name) in
            [(Menu::File, "File"), (Menu::View, "View"), (Menu::Repository, "Repository"), (Menu::Branch, "Branch"), (Menu::Help, "Help")]
        {
            let row = section.lines().find(|line| line.starts_with(&format!("| {name} |"))).unwrap();
            // ``Ctrl+` `` is how Markdown writes one with a backtick in it.
            let plain = row.replace("``Ctrl+` ``", "`Ctrl+GRAVE`");
            let wanted: HashSet<String> = plain.split('`').skip(1).step_by(2).map(|keys| keys.replace("GRAVE", "`")).collect();
            let ours: HashSet<String> = CommandId::ALL
                .iter()
                .map(|id| id.command())
                .filter(|command| command.menu == menu && !command.keys(System::Linux).is_empty())
                .map(|command| command.keys(System::Linux).to_owned())
                .collect();
            assert_eq!(ours, wanted, "{name}");
        }
    }

    #[test]
    fn the_menu_bar_has_them_all_in_their_order() {
        let menus = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/qml/Window/MainMenu.qml")).unwrap();
        let mut menu = String::new();
        let mut found = Vec::new();
        for line in menus.lines().map(str::trim) {
            if let Some(title) = line.strip_prefix("title: \"&") {
                menu = title.trim_end_matches('"').to_owned();
            } else if let Some(name) = line.strip_prefix("Entry { command: \"") {
                found.push((menu.clone(), name.split('"').next().unwrap().to_owned()));
            }
        }
        let wanted: Vec<_> = CommandId::ALL.iter().map(|id| (id.command().menu.name().to_owned(), id.command().name.to_owned())).collect();
        assert_eq!(found, wanted);
    }

    #[test]
    fn a_command_that_nobody_does_is_not_alive() {
        let mut table = Table::new();
        let shown = table.shown(CommandId::Push, System::Linux);
        assert!(!shown.is_on && shown.reason == "Not in this version yet");
        table.set(CommandId::Push, State::on());
        assert!(!table.shown(CommandId::Push, System::Linux).is_on && table.handler(CommandId::Push).is_none());
        table.handle(CommandId::Push, Handler::Window);
        assert!(table.shown(CommandId::Push, System::Linux).is_on);
        table.set(CommandId::Push, State::off("Something is being pushed"));
        let shown = table.shown(CommandId::Push, System::Linux);
        assert_eq!((shown.is_on, shown.reason.as_str()), (false, "Something is being pushed"));
        assert!(table.handler(CommandId::Push).is_none(), "its keys do nothing either");
    }

    #[test]
    fn a_handler_is_what_was_given() {
        let is_done = Arc::new(AtomicBool::new(false));
        let mut table = Table::new();
        let done = Arc::clone(&is_done);
        table.handle(CommandId::NewRepository, Handler::does(move || done.store(true, Ordering::SeqCst)));
        match table.handler(CommandId::NewRepository) {
            Some(Handler::Does(what)) => what(),
            _ => panic!("it has a handler of its own"),
        }
        assert!(is_done.load(Ordering::SeqCst));
    }

    #[test]
    fn a_change_is_told_only_when_there_is_one() {
        let mut table = Table::new();
        let state = || State::on().titled("Hide stashed changes").about("a & b").marked(true);
        assert!(table.set(CommandId::StashedChanges, state()));
        assert!(!table.set(CommandId::StashedChanges, state()));
        let shown = table.shown(CommandId::StashedChanges, System::Linux);
        assert_eq!((shown.text, shown.subject.as_str(), shown.mark), ("Hide stashed changes", "a & b", Some(true)));
    }

    /// A command without a handler is dead in the menu.
    #[test]
    fn every_command_is_done_by_somebody() {
        let left = of_the_frame().without_handler();
        assert!(left.is_empty(), "{left:?}");
    }

    /// What the window does has to be known there by its name: as a dialog, a foldout, or in the screen that hears it.
    #[test]
    fn the_window_knows_what_it_has_to_do() {
        let mut known = String::new();
        let mut folders = vec![std::path::PathBuf::from(concat!(env!("CARGO_MANIFEST_DIR"), "/qml"))];
        while let Some(folder) = folders.pop() {
            for entry in std::fs::read_dir(folder).unwrap() {
                let path = entry.unwrap().path();
                if path.is_dir() {
                    folders.extend((!path.ends_with("tests")).then_some(path));
                } else if !path.ends_with("MainMenu.qml") && path.extension().is_some_and(|ending| ending == "qml") {
                    known += &std::fs::read_to_string(path).unwrap();
                }
            }
        }
        let table = of_the_frame();
        for id in CommandId::ALL {
            let name = id.command().name;
            if matches!(table.entry(*id).handler, Some(Handler::Window)) {
                assert!(known.contains(&format!("\"{name}\"")), "nothing in the window does {name}");
            }
        }
    }

    /// One that needs a repository begins as off. Exactly one place has to say when it is on, or it stays off forever, or two places contradict each other.
    #[test]
    fn each_command_about_a_repository_has_one_who_says_when_it_can_be_used() {
        let mut told: Vec<_> = crate::possible::decided()
            .chain(crate::open::WITH_ONE)
            .chain([CommandId::Find])
            .chain(pane_commands(None).map(|(id, _)| id))
            .map(|id| id as usize)
            .collect();
        told.sort_unstable();
        let need: Vec<_> = CommandId::ALL.iter().filter(|id| id.command().needs == Needs::Repository).map(|id| *id as usize).collect();
        assert_eq!(told, need);
    }

    #[test]
    fn what_is_off_says_why() {
        let table = of_the_frame();
        for id in CommandId::ALL {
            let shown = table.shown(*id, System::Linux);
            assert_eq!(shown.is_on, shown.reason.is_empty(), "{id:?}");
            assert!(!shown.reason.ends_with('.') && shown.reason != "Not in this version yet", "{id:?}: {}", shown.reason);
        }
    }
}
