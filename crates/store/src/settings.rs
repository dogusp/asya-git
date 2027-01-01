//! What the user chose in the settings (docs/DESIGN.md §6). Name, email and the default branch are Git's own settings and stand in Git's files.

use std::path::PathBuf;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use serde_json::Value;

use crate::{
    file::Paper,
    kept::Other,
    migrate::{self, Fields, Step},
    notice::Document,
    path,
};

/// Every setting. A change counts at once.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    /// How the app looks.
    pub appearance: Appearance,
    /// Programs of the user's that it opens things with.
    pub integrations: Integrations,
    /// Which `git` it runs.
    pub git: GitProgram,
    /// What it tells about while its window is not looked at.
    pub notifications: Notifications,
    /// What it asks before doing.
    pub prompts: Prompts,
    /// Writing commits.
    pub commits: Commits,
    /// How changes are shown.
    pub diffs: Diffs,
    /// What it does on its own.
    pub advanced: Advanced,
    /// What makes it easier to use.
    pub accessibility: Accessibility,
    #[serde(flatten)]
    other: Other,
}

/// How the app looks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Appearance {
    /// Light or dark.
    pub theme: Theme,
    /// The colour of buttons, links and marks.
    pub accent: Accent,
    /// How large text is.
    pub text_size: TextSize,
    /// How wide a tab in a file is.
    pub tab_width: TabWidth,
    /// How dates are written.
    pub dates: Dates,
    /// Whether the toolbar has the part for worktrees.
    pub worktrees_in_toolbar: bool,
    #[serde(flatten)]
    other: Other,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            theme: Theme::default(),
            accent: Accent::default(),
            text_size: TextSize::default(),
            tab_width: TabWidth::default(),
            dates: Dates::default(),
            worktrees_in_toolbar: true,
            other: Other::default(),
        }
    }
}

/// Light or dark.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Theme {
    /// As the system is.
    #[default]
    System,
    /// Always light.
    Light,
    /// Always dark.
    Dark,
}

/// The accent: the system's, or one of Asya's eight.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
#[allow(missing_docs, reason = "the names say it")]
pub enum Accent {
    /// The system's, or blue where it has none.
    System,
    #[default]
    Blue,
    Purple,
    Pink,
    Red,
    Orange,
    Yellow,
    Green,
    Graphite,
}

/// The size of text in per cent of the usual one: 90 to 200.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "u16", into = "u16")]
pub struct TextSize(u16);

impl TextSize {
    /// The smallest.
    pub const SMALLEST: u16 = 90;
    /// The largest.
    pub const LARGEST: u16 = 200;

    /// The nearest there is to `percent`.
    #[must_use]
    pub const fn new(percent: u16) -> Self {
        match percent {
            ..Self::SMALLEST => Self(Self::SMALLEST),
            Self::LARGEST.. => Self(Self::LARGEST),
            _ => Self(percent),
        }
    }

    /// In per cent.
    #[must_use]
    pub const fn percent(self) -> u16 {
        self.0
    }
}

impl Default for TextSize {
    fn default() -> Self {
        Self(100)
    }
}

impl From<u16> for TextSize {
    fn from(percent: u16) -> Self {
        Self::new(percent)
    }
}

impl From<TextSize> for u16 {
    fn from(size: TextSize) -> Self {
        size.0
    }
}

/// How many letters a tab is wide: 1 to 16.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(from = "u8", into = "u8")]
pub struct TabWidth(u8);

impl TabWidth {
    /// The nearest there is to `letters`.
    #[must_use]
    pub const fn new(letters: u8) -> Self {
        match letters {
            0 => Self(1),
            16.. => Self(16),
            _ => Self(letters),
        }
    }

    /// In letters.
    #[must_use]
    pub const fn letters(self) -> u8 {
        self.0
    }
}

/// Eight, as in terminals, in Git and at the services.
impl Default for TabWidth {
    fn default() -> Self {
        Self(8)
    }
}

impl From<u8> for TabWidth {
    fn from(letters: u8) -> Self {
        Self::new(letters)
    }
}

impl From<TabWidth> for u8 {
    fn from(width: TabWidth) -> Self {
        width.0
    }
}

/// How dates are written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Dates {
    /// "4 minutes ago".
    #[default]
    Relative,
    /// The date and the time, as the system writes them.
    Absolute,
}

/// Programs of the user's that the app opens things with.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Integrations {
    /// The editor. None: the first one found.
    pub editor: Option<Program>,
    /// The terminal. None: the system's.
    pub terminal: Option<Program>,
    #[serde(flatten)]
    other: Other,
}

/// An editor or a terminal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Program {
    /// One the app found on this computer, by its name: its place changes with updates.
    Found(String),
    /// A command of the user's own.
    Own(OwnProgram),
}

/// A command of the user's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnProgram {
    /// The program, by its whole path.
    #[serde(with = "path")]
    pub program: PathBuf,
    /// Its arguments as typed.
    #[serde(default)]
    pub arguments: String,
    #[serde(flatten)]
    other: Other,
}

impl OwnProgram {
    /// This one.
    #[must_use]
    pub fn new(program: impl Into<PathBuf>, arguments: impl Into<String>) -> Self {
        Self { program: program.into(), arguments: arguments.into(), other: Other::default() }
    }
}

/// Which `git` the app runs.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct GitProgram {
    /// The user's choice. None: the one shipped with the app, or the system's.
    #[serde(with = "path::option")]
    pub program: Option<PathBuf>,
    #[serde(flatten)]
    other: Other,
}

/// What the app tells about while its window is not looked at.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own in the settings")]
pub struct Notifications {
    /// Anything at all.
    pub enabled: bool,
    /// Checks of the user's pull requests that failed.
    pub failed_checks: bool,
    /// Reviews of the user's pull requests.
    pub reviews: bool,
    /// Comments on the user's pull requests.
    pub comments: bool,
    #[serde(flatten)]
    other: Other,
}

impl Default for Notifications {
    fn default() -> Self {
        Self { enabled: true, failed_checks: true, reviews: true, comments: true, other: Other::default() }
    }
}

/// What the app asks before doing. Where something would be gone for good, because there is no trash, it always asks: no switch leads past that.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own in the settings")]
pub struct Prompts {
    /// Taking a repository from the list.
    pub remove_repository: bool,
    /// Moving changes to the trash.
    pub discard_changes: bool,
    /// Throwing a stash away.
    pub discard_stash: bool,
    /// Going to a commit that is no branch.
    pub check_out_commit: bool,
    /// Replacing commits at the remote.
    pub force_push: bool,
    /// Undoing a commit.
    pub undo_commit: bool,
    /// Writing over a commit message that was begun.
    pub replace_message: bool,
    /// Committing files that the filter hides.
    pub commit_hidden_files: bool,
    /// What becomes of open changes when the branch is switched.
    pub changes_on_switch: OnSwitch,
    #[serde(flatten)]
    other: Other,
}

impl Default for Prompts {
    fn default() -> Self {
        Self {
            remove_repository: true,
            discard_changes: true,
            discard_stash: true,
            check_out_commit: true,
            force_push: true,
            undo_commit: true,
            replace_message: true,
            commit_hidden_files: true,
            changes_on_switch: OnSwitch::default(),
            other: Other::default(),
        }
    }
}

/// What becomes of open changes when the branch is switched.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum OnSwitch {
    /// The user is asked.
    #[default]
    Ask,
    /// They are put aside on the branch that is left.
    Leave,
    /// They come along.
    Bring,
}

/// Writing commits.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Commits {
    /// A warning when the summary is longer than services show.
    pub warn_of_long_summary: bool,
    #[serde(flatten)]
    other: Other,
}

impl Default for Commits {
    fn default() -> Self {
        Self { warn_of_long_summary: true, other: Other::default() }
    }
}

/// How changes are shown.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Diffs {
    /// Old and new beside each other.
    pub side_by_side: bool,
    /// Without what changed in spaces only.
    pub hide_whitespace: bool,
    /// Long lines go on in the next row.
    pub wrap_lines: bool,
    #[serde(flatten)]
    other: Other,
}

impl Default for Diffs {
    fn default() -> Self {
        Self { side_by_side: false, hide_whitespace: false, wrap_lines: true, other: Other::default() }
    }
}

/// What the app does on its own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a switch of its own in the settings")]
pub struct Advanced {
    /// Fetching from the remotes now and then.
    pub background_fetch: bool,
    /// Marks in the list of repositories: open changes, commits to push and pull.
    pub state_in_list: bool,
    /// Looking for a new version of the app.
    pub look_for_new_version: bool,
    /// A log that also has paths, names of branches and addresses, to find an error with.
    pub detailed_log: bool,
    #[serde(flatten)]
    other: Other,
}

impl Default for Advanced {
    fn default() -> Self {
        Self { background_fetch: true, state_in_list: true, look_for_new_version: true, detailed_log: false, other: Other::default() }
    }
}

/// What makes the app easier to use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Accessibility {
    /// A line under links in text.
    pub underline_links: bool,
    /// Check marks beside the chosen lines of a diff.
    pub marks_in_diff: bool,
    /// Whether things move.
    pub motion: Motion,
    #[serde(flatten)]
    other: Other,
}

impl Default for Accessibility {
    fn default() -> Self {
        Self { underline_links: true, marks_in_diff: true, motion: Motion::default(), other: Other::default() }
    }
}

/// Whether things move.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Motion {
    /// As the system is set.
    #[default]
    System,
    /// They change at once.
    Reduced,
    /// They move.
    Full,
}

impl Paper for Settings {
    const DOCUMENT: Document = Document::Settings;
    const STEPS: &'static [Step] = migrate::SETTINGS;

    /// One value that can't be read does not cost the others: it is left out, and told.
    fn read(fields: Fields) -> Option<(Self, Vec<String>)> {
        if let Some(settings) = parse(Value::Object(fields.clone())) {
            return Some((settings, Vec::new()));
        }
        let mut readable = Fields::new();
        let mut strange = Vec::new();
        for (group, value) in fields {
            let Value::Object(values) = value else {
                keep(value, group.clone(), |value| within(&group, value), &mut readable, &mut strange);
                continue;
            };
            let mut good = Fields::new();
            for (name, value) in values {
                let place = format!("{group}.{name}");
                let mut bad = Vec::new();
                keep(value, name.clone(), |value| within(&group, within(&name, value)), &mut good, &mut bad);
                if !bad.is_empty() {
                    strange.push(place);
                }
            }
            readable.insert(group, Value::Object(good));
        }
        Some((parse(Value::Object(readable))?, strange))
    }
}

/// Puts `value` into `readable`, if the settings can be read with it at the place `placed` gives it.
fn keep(value: Value, name: String, placed: impl Fn(Value) -> Value, readable: &mut Fields, strange: &mut Vec<String>) {
    if parse::<Settings>(placed(value.clone())).is_some() {
        readable.insert(name, value);
    } else {
        strange.push(name);
    }
}

fn within(name: &str, value: Value) -> Value {
    Value::Object(Fields::from_iter([(name.to_owned(), value)]))
}

fn parse<T: DeserializeOwned>(value: Value) -> Option<T> {
    serde_json::from_value(value).ok()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn read(value: Value) -> (Settings, Vec<String>) {
        let Value::Object(fields) = value else { panic!("no object") };
        Settings::read(fields).unwrap()
    }

    #[test]
    fn nothing_written_means_the_defaults() {
        let (settings, strange) = read(json!({}));
        assert_eq!((settings, strange), (Settings::default(), vec![]));
        let (settings, _) = read(json!({ "appearance": { "theme": "dark" } }));
        assert_eq!(settings.appearance.theme, Theme::Dark);
        assert!(settings.appearance.worktrees_in_toolbar && settings.prompts.force_push && settings.advanced.background_fetch);
    }

    #[test]
    fn every_setting_comes_back() {
        let appearance = Appearance {
            theme: Theme::Light,
            accent: Accent::Graphite,
            text_size: TextSize::new(150),
            tab_width: TabWidth::new(4),
            dates: Dates::Absolute,
            worktrees_in_toolbar: false,
            other: Other::default(),
        };
        let mut settings = Settings { appearance, ..Settings::default() };
        settings.integrations.editor = Some(Program::Own(OwnProgram::new("/opt/quill/quill", "--wait \"%TARGET_PATH%\"")));
        settings.integrations.terminal = Some(Program::Found("Konsole".into()));
        settings.git.program = Some("/opt/git/bin/git".into());
        settings.notifications.comments = false;
        settings.prompts.changes_on_switch = OnSwitch::Bring;
        settings.prompts.undo_commit = false;
        settings.commits.warn_of_long_summary = false;
        settings.diffs = Diffs { side_by_side: true, hide_whitespace: true, wrap_lines: false, other: Other::default() };
        settings.advanced.detailed_log = true;
        settings.accessibility.motion = Motion::Reduced;
        let (again, strange) = read(serde_json::to_value(&settings).unwrap());
        assert_eq!((again, strange), (settings, vec![]));
    }

    #[test]
    fn sizes_stay_within_their_limits() {
        assert_eq!([0, 90, 125, 200, u16::MAX].map(|size| TextSize::new(size).percent()), [90, 90, 125, 200, 200]);
        assert_eq!([0, 1, 8, 16, 255].map(|width| TabWidth::new(width).letters()), [1, 1, 8, 16, 16]);
        let (settings, _) = read(json!({ "appearance": { "text_size": 4000, "tab_width": 0 } }));
        assert_eq!((settings.appearance.text_size.percent(), settings.appearance.tab_width.letters()), (200, 1));
    }

    #[test]
    fn one_strange_value_costs_no_other() {
        let (settings, mut strange) = read(json!({
            "appearance": { "theme": "sepia", "accent": "red", "glow": 3 },
            "diffs": 12,
            "git": { "program": 5 },
            "advanced": { "background_fetch": false },
            "tides": ["high"],
        }));
        strange.sort();
        assert_eq!(strange, ["appearance.theme", "diffs", "git.program"]);
        assert_eq!((settings.appearance.theme, settings.appearance.accent), (Theme::System, Accent::Red));
        assert!(!settings.advanced.background_fetch);
        assert_eq!(settings.diffs, Diffs::default());
        let written = serde_json::to_value(&settings).unwrap();
        assert_eq!((&written["appearance"]["glow"], &written["tides"]), (&json!(3), &json!(["high"])));
    }

    #[test]
    fn unknown_fields_come_back_on_every_level() {
        let own = json!({ "own": { "program": "/opt/quill", "arguments": "", "icon": "q.png" } });
        let value = json!({ "integrations": { "editor": own, "shell": 1 }, "prompts": { "sink": true }, "tides": { "high": 2 } });
        let written = serde_json::to_value(read(value.clone()).0).unwrap();
        assert_eq!(written["integrations"]["editor"], own);
        assert_eq!(written["integrations"]["shell"], 1);
        assert_eq!(written["prompts"]["sink"], true);
        assert_eq!(written["tides"], value["tides"]);
    }
}
