//! The settings by name, as the settings window asks for them (docs/DESIGN.md §6): every one is a number there, a switch 0 or 1, a choice its place in the
//! list. What each of them does is done by who reads the settings.

use asya_for_git_core::Revoked;
use asya_for_git_model::AccountId;
use asya_for_git_store::{Accent, Dates, Motion, OnSwitch, Settings, TabWidth, TextSize, Theme};

use crate::{
    commands::{CommandId, Handler, Table},
    desk,
    notices::{self, Banner, Kind},
    open,
    questions::{self, Question},
};

/// A setting with its name.
struct Setting {
    name: &'static str,
    read: fn(&Settings) -> i32,
    write: fn(&mut Settings, i32),
}

macro_rules! switch {
    ($name:literal, $($field:ident).+) => {
        Setting { name: $name, read: |settings| settings.$($field).+.into(), write: |settings, value| settings.$($field).+ = value != 0 }
    };
}

/// A value that is not in the list changes nothing.
macro_rules! choice {
    ($name:literal, $($field:ident).+, $all:expr) => {
        Setting {
            name: $name,
            read: |settings| $all.iter().position(|value| *value == settings.$($field).+).and_then(|place| i32::try_from(place).ok()).unwrap_or(0),
            write: |settings, value| {
                if let Some(value) = usize::try_from(value).ok().and_then(|place| $all.get(place)) {
                    settings.$($field).+ = *value;
                }
            },
        }
    };
}

const THEMES: [Theme; 3] = [Theme::System, Theme::Light, Theme::Dark];
const ACCENTS: [Accent; 9] = [
    Accent::System,
    Accent::Blue,
    Accent::Purple,
    Accent::Pink,
    Accent::Red,
    Accent::Orange,
    Accent::Yellow,
    Accent::Green,
    Accent::Graphite,
];
const DATES: [Dates; 2] = [Dates::Relative, Dates::Absolute];
const ON_SWITCH: [OnSwitch; 3] = [OnSwitch::Ask, OnSwitch::Leave, OnSwitch::Bring];
const MOTIONS: [Motion; 3] = [Motion::System, Motion::Reduced, Motion::Full];

const ALL: [Setting; 30] = [
    choice!("theme", appearance.theme, THEMES),
    choice!("accent", appearance.accent, ACCENTS),
    Setting {
        name: "textSize",
        read: |settings| settings.appearance.text_size.percent().into(),
        write: |settings, value| settings.appearance.text_size = TextSize::new(u16::try_from(value).unwrap_or(0)),
    },
    Setting {
        name: "tabWidth",
        read: |settings| settings.appearance.tab_width.letters().into(),
        write: |settings, value| settings.appearance.tab_width = TabWidth::new(u8::try_from(value).unwrap_or(0)),
    },
    choice!("dates", appearance.dates, DATES),
    switch!("worktreesInToolbar", appearance.worktrees_in_toolbar),
    switch!("notifications", notifications.enabled),
    switch!("notifyChecks", notifications.failed_checks),
    switch!("notifyReviews", notifications.reviews),
    switch!("notifyComments", notifications.comments),
    switch!("askRemove", prompts.remove_repository),
    switch!("askDiscard", prompts.discard_changes),
    switch!("askDiscardStash", prompts.discard_stash),
    switch!("askCheckOut", prompts.check_out_commit),
    switch!("askForcePush", prompts.force_push),
    switch!("askUndo", prompts.undo_commit),
    switch!("askReplaceMessage", prompts.replace_message),
    switch!("askHiddenFiles", prompts.commit_hidden_files),
    choice!("changesOnSwitch", prompts.changes_on_switch, ON_SWITCH),
    switch!("warnOfLongSummary", commits.warn_of_long_summary),
    switch!("sideBySide", diffs.side_by_side),
    switch!("hideWhitespace", diffs.hide_whitespace),
    switch!("wrapLines", diffs.wrap_lines),
    switch!("backgroundFetch", advanced.background_fetch),
    switch!("stateInList", advanced.state_in_list),
    switch!("lookForNewVersion", advanced.look_for_new_version),
    switch!("detailedLog", advanced.detailed_log),
    switch!("underlineLinks", accessibility.underline_links),
    switch!("marksInDiff", accessibility.marks_in_diff),
    choice!("motion", accessibility.motion, MOTIONS),
];

/// All of them as they are now.
pub(crate) fn values(settings: &Settings) -> Vec<(&'static str, i32)> {
    ALL.iter().map(|setting| (setting.name, (setting.read)(settings))).collect()
}

/// Changes one. It counts at once.
pub(crate) fn set(name: &str, value: i32) {
    let Some(setting) = ALL.iter().find(|setting| setting.name == name) else {
        tracing::error!(name, "there is no such setting");
        return;
    };
    desk::change_settings(|settings| (setting.write)(settings, value));
}

/// Asks first. Nothing in the repositories changes; the tokens go.
pub(crate) fn sign_out_asking(account: AccountId, login: &str) {
    let host = account.host.as_str().to_owned();
    let text = "Your repositories and your work stay on this computer. Pushing, pulling and pull requests there need a sign-in again.";
    questions::ask(Question::new(format!("Sign {login} out of {host}?"), text).way("Sign out", move || {
        desk::spawn(sign_out(account.clone()));
    }));
}

async fn sign_out(account: AccountId) {
    let Some(core) = open::core() else { return };
    notices::action_begins();
    // Nobody knows it any more once the account is gone.
    let page = core.permissions_page(&account).ok();
    let host = account.host.as_str();
    match (core.sign_out(&account).await, page) {
        (Err(failure), _) => notices::failed("The sign-in was not removed.", &failure, &[]),
        (Ok(Revoked::Yes), _) | (Ok(_), None) => notices::show(Banner::new(Kind::Done, format!("Signed out of {host}."))),
        (Ok(_), Some(page)) => {
            let text =
                format!("Signed out here. {host} still lists Asya for Git among the apps you allowed; you can take that back there.");
            let act = std::sync::Arc::new(move || {
                let (core, page) = (core.clone(), page.clone());
                desk::spawn(async move {
                    if let Err(failure) = core.open_page(&page, None).await {
                        notices::failed("The page could not be opened.", &failure, &[]);
                    }
                });
            });
            notices::show(Banner::new(Kind::Done, text).with_action("Open its settings", act));
        }
    }
}

/// The commands that open these windows.
pub(crate) fn add_to(table: &mut Table) {
    table.handle(CommandId::Settings, Handler::Window);
    table.handle(CommandId::RepositorySettings, Handler::Window);
    table.handle(CommandId::About, Handler::Window);
}

#[cfg(test)]
mod tests {
    use std::{collections::HashSet, path::Path};

    use super::*;

    #[test]
    fn each_has_a_name_of_its_own_and_keeps_what_it_is_given() {
        assert_eq!(ALL.iter().map(|setting| setting.name).collect::<HashSet<_>>().len(), ALL.len());
        for setting in &ALL {
            let mut settings = Settings::default();
            let before = (setting.read)(&settings);
            // Each of them can be that, and nothing else changes with it.
            let other = match setting.name {
                "textSize" => 150,
                _ => i32::from(before != 1),
            };
            (setting.write)(&mut settings, other);
            assert_eq!((setting.read)(&settings), other, "{}", setting.name);
            let changed = values(&settings).into_iter().zip(values(&Settings::default())).filter(|(new, old)| new != old).count();
            assert_eq!(changed, 1, "{}", setting.name);
        }
    }

    /// What stands in the files with this ending below a folder.
    fn sources(folder: &Path, ending: &str, all: &mut String) {
        for entry in std::fs::read_dir(folder).unwrap().map(Result::unwrap) {
            let path = entry.path();
            if path.is_dir() {
                sources(&path, ending, all);
            } else if path.extension().is_some_and(|own| own == ending) && !path.ends_with("src/preferences.rs") {
                all.push_str(&std::fs::read_to_string(&path).unwrap());
            }
        }
    }

    /// Whether the code reads a field. "Don't ask again" only writes it.
    fn is_read(code: &str, field: &str) -> bool {
        code.match_indices(&format!(".{field}")).any(|(at, found)| {
            let rest = &code[at + found.len()..];
            !rest.starts_with(|c: char| c.is_alphanumeric() || c == '_') && !rest.starts_with(" = ")
        })
    }

    #[test]
    fn a_setting_that_is_only_written_has_no_reader() {
        assert!(is_read("if settings.prompts.undo_commit {", "undo_commit"));
        assert!(!is_read("|settings| settings.prompts.undo_commit = false", "undo_commit") && !is_read("x.undo_commits", "undo_commit"));
    }

    #[test]
    fn every_setting_does_something() {
        let app = Path::new(env!("CARGO_MANIFEST_DIR"));
        let (mut rust, mut qml) = (String::new(), String::new());
        sources(&app.join("src"), "rs", &mut rust);
        sources(&app.join("../crates/core/src"), "rs", &mut rust);
        for folder in ["Controls", "Window"] {
            sources(&app.join("qml").join(folder), "qml", &mut qml);
        }
        // The names and their fields, as they stand in the table above.
        let table = include_str!("preferences.rs");
        let table = &table[table.find("const ALL: ").unwrap()..table.find("/// All of them as they are now.").unwrap()];
        for setting in &ALL {
            let (_, rest) = table.split_once(&format!("\"{}\"", setting.name)).unwrap();
            let path = rest.trim_start_matches(|c: char| !c.is_alphabetic()).trim_start_matches("read: |settings| settings.");
            let field = path.split(|c: char| !c.is_alphanumeric() && c != '_' && c != '.').next().unwrap().split('.').nth(1).unwrap();
            let is_used = is_read(&rust, field) || qml.contains(&format!("values.{}", setting.name));
            assert!(is_used, "nothing reads {} ({field})", setting.name);
        }
    }

    #[test]
    fn a_choice_that_is_not_there_changes_nothing() {
        let theme = ALL.iter().find(|setting| setting.name == "theme").unwrap();
        let mut settings = Settings::default();
        (theme.write)(&mut settings, 3);
        (theme.write)(&mut settings, -1);
        assert_eq!(settings, Settings::default());
    }
}
