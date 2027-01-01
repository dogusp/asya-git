//! `Commands`: the table of commands for menus and keys.

use core::pin::Pin;

use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QList, QString, QStringList, QVariant};

use super::values::{object, text};
use crate::{
    commands::{CommandId, EditorFacts, Shown, editor},
    desk::{self, News},
    system::System,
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
        include!("cxx-qt-lib/qvariant.h");
        /// Any value.
        type QVariant = cxx_qt_lib::QVariant;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qml_singleton]
        #[qproperty(QVariant, entries, READ, NOTIFY)]
        type Commands = super::CommandsRust;

        /// Does what the command with this name says, if it makes sense now.
        #[qinvokable]
        fn run(self: &Commands, name: &QString);

        /// What the field with the keyboard is and can: "field" if there is one, "readOnly", "canUndo", "canRedo", "canPaste", "selection",
        /// "text".
        #[qinvokable]
        fn report_editor(self: &Commands, facts: &QStringList);

        /// The window itself does this one.
        #[qsignal]
        fn asked(self: Pin<&mut Commands>, name: &QString);
    }

    impl cxx_qt::Threading for Commands {}
    impl cxx_qt::Initialize for Commands {}
}

/// Behind [`qobject::Commands`].
pub struct CommandsRust {
    /// An object with one property for each command, by its name: `text`, `subject`, `keys`, `usable`, `reason`, `markable`, `marked`.
    entries: QVariant,
}

impl Default for CommandsRust {
    fn default() -> Self {
        Self { entries: entries() }
    }
}

fn entries() -> QVariant {
    desk::with_commands(|table| object(CommandId::ALL.iter().map(|id| (id.command().name, entry(&table.shown(*id, System::HERE))))))
}

fn entry(shown: &Shown) -> QVariant {
    object([
        ("text", text(shown.text)),
        ("subject", text(&shown.subject)),
        ("keys", text(shown.keys)),
        ("usable", QVariant::from(&shown.is_on)),
        ("reason", text(&shown.reason)),
        ("markable", QVariant::from(&shown.mark.is_some())),
        ("marked", QVariant::from(&shown.mark.unwrap_or_default())),
    ])
}

/// The facts of a field, from their names.
fn facts(names: &[String]) -> Option<EditorFacts> {
    let has = |wanted: &str| names.iter().any(|name| name == wanted);
    has("field").then(|| EditorFacts {
        is_read_only: has("readOnly"),
        can_undo: has("canUndo"),
        can_redo: has("canRedo"),
        can_paste: has("canPaste"),
        has_selection: has("selection"),
        has_text: has("text"),
    })
}

impl qobject::Commands {
    fn run(&self, name: &QString) {
        if let Some(id) = CommandId::named(&name.to_string()) {
            desk::run_command(id);
        } else {
            tracing::error!(%name, "there is no such command");
        }
    }

    fn report_editor(&self, names: &QStringList) {
        let names: Vec<_> = QList::<QString>::from(names).iter().map(ToString::to_string).collect();
        desk::set_commands(editor(facts(&names)));
    }
}

impl cxx_qt::Initialize for qobject::Commands {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| match news {
            News::Commands => object.look_again(),
            News::Asked(id) => object.asked(&QString::from(id.command().name)),
            _ => {}
        });
        // What changed between the first look and now, nobody told.
        self.look_again();
    }
}

impl qobject::Commands {
    fn look_again(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().entries = entries();
        self.entries_changed();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_field_is_there_only_if_it_is_said() {
        let named = |names: &[&str]| facts(&names.iter().map(ToString::to_string).collect::<Vec<_>>());
        assert_eq!(named(&["canUndo"]), None);
        let field = named(&["field", "readOnly", "text"]).unwrap();
        assert!(field.is_read_only && field.has_text && !field.can_undo && !field.has_selection);
    }
}
