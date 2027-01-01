//! The commands that the frame does itself: ending, the size of text, full screen, the width of the pane, and what a text field can do.

use asya_for_git_system::{folders::Folders, open};

use super::{CommandId, Handler, State, Table};
use crate::{desk, look, notices, window};

/// Where problems are reported.
const PROBLEMS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new");

/// The table with the frame's own handlers.
pub(crate) fn of_the_frame() -> Table {
    let mut table = Table::new();
    let does: [(CommandId, fn()); 8] = [
        (CommandId::Exit, desk::quit),
        (CommandId::TextUsual, look::usual_text),
        (CommandId::TextLarger, look::larger_text),
        (CommandId::TextSmaller, look::smaller_text),
        (CommandId::PaneWider, || window::panes::step(1)),
        (CommandId::PaneNarrower, || window::panes::step(-1)),
        (CommandId::ReportProblem, report_problem),
        (CommandId::ShowLogs, show_logs),
    ];
    for (id, what) in does {
        table.handle(id, Handler::does(what));
    }
    for id in CommandId::ALL.iter().filter(|id| id.belongs_to_fields()).chain(&[CommandId::FullScreen]) {
        table.handle(*id, Handler::Window);
    }
    for (id, state) in editor(None).into_iter().chain(pane_commands(None)) {
        table.set(id, state);
    }
    table.set(CommandId::FullScreen, State::on().marked(false));
    super::repositories::add_to(&mut table);
    crate::branching::add_to(&mut table);
    crate::changing::add_to(&mut table);
    crate::history::add_to(&mut table);
    crate::preferences::add_to(&mut table);
    crate::syncing::add_to(&mut table);
    crate::at_service::add_to(&mut table);
    table
}

fn report_problem() {
    desk::spawn(async {
        if let Err(error) = open::link(PROBLEMS, None).await {
            notices::trouble("The page could not be opened.", &error.to_string());
        }
    });
}

fn show_logs() {
    desk::spawn(async {
        let Ok(folders) = Folders::of_this_user() else { return };
        if let Err(error) = open::folder(&folders.logs, None).await {
            notices::trouble("The folder with the logs could not be opened.", &error.to_string());
        }
    });
}

/// What QML reports of the field that has the keyboard.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "they are the facts of a Qt text field, one by one")]
pub(crate) struct EditorFacts {
    pub(crate) is_read_only: bool,
    pub(crate) can_undo: bool,
    pub(crate) can_redo: bool,
    pub(crate) can_paste: bool,
    pub(crate) has_selection: bool,
    pub(crate) has_text: bool,
}

/// What can be done with the field that has the keyboard, or with none.
pub(crate) fn editor(field: Option<EditorFacts>) -> [(CommandId, State); 6] {
    use CommandId as C;
    let Some(field) = field else {
        return [C::Undo, C::Redo, C::Cut, C::Copy, C::Paste, C::SelectAll].map(|id| (id, State::off("No text field has the keyboard")));
    };
    let when = |is_on: bool, reason: &str| if is_on { State::on() } else { State::off(reason) };
    let changes =
        |is_on: bool, reason: &str| if field.is_read_only { State::off("This text can't be changed") } else { when(is_on, reason) };
    [
        (C::Undo, changes(field.can_undo, "Nothing to undo")),
        (C::Redo, changes(field.can_redo, "Nothing to redo")),
        (C::Cut, changes(field.has_selection, "No text is selected")),
        (C::Copy, when(field.has_selection, "No text is selected")),
        (C::Paste, changes(field.can_paste, "The clipboard has no text")),
        (C::SelectAll, when(field.has_text, "The field is empty")),
    ]
}

/// Whether the pane can be wider and narrower: its room, or None while there is no pane.
pub(crate) fn pane_commands(room: Option<(bool, bool)>) -> [(CommandId, State); 2] {
    let state = |is_on: Option<bool>, reason: &str| match is_on {
        Some(true) => State::on(),
        Some(false) => State::off(reason),
        None => State::off("No pane is open"),
    };
    [
        (CommandId::PaneWider, state(room.map(|(wider, _)| wider), "It is as wide as it gets")),
        (CommandId::PaneNarrower, state(room.map(|(_, narrower)| narrower), "It is as narrow as it gets")),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(field: Option<EditorFacts>) -> Vec<&'static str> {
        editor(field).into_iter().filter(|(_, state)| state.is_on()).map(|(id, _)| id.command().name).collect()
    }

    #[test]
    fn a_field_says_what_can_be_done_with_it() {
        let empty =
            EditorFacts { is_read_only: false, can_undo: false, can_redo: false, can_paste: false, has_selection: false, has_text: false };
        assert!(on(None).is_empty() && on(Some(empty)).is_empty());
        let full = EditorFacts { can_undo: true, can_redo: true, can_paste: true, has_selection: true, has_text: true, ..empty };
        assert_eq!(on(Some(full)), ["undo", "redo", "cut", "copy", "paste", "select-all"]);
        assert_eq!(on(Some(EditorFacts { is_read_only: true, ..full })), ["copy", "select-all"]);
    }

    #[test]
    fn a_pane_stops_at_its_limits() {
        let on = |room| pane_commands(room).map(|(_, state)| state.is_on());
        assert_eq!([on(None), on(Some((true, false))), on(Some((true, true)))], [[false, false], [true, false], [true, true]]);
    }
}
