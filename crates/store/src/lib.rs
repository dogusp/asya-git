//! What Asya for Git keeps on disk (docs/ARCHITECTURE.md §9): the user's settings in `settings.json`, and what the app remembers from one start to
//! the next in `state.json`.
//!
//! [`Store::open`] reads both, and [`Store::change_settings`] and [`Store::change_state`] change them in memory at once; a thread of its own writes
//! them a moment later. A file is never half written, a damaged one is never thrown away, and one of a newer version is never written over.
//! No token and nothing of a repository's content belongs in here.

mod disk;
mod file;
mod kept;
mod migrate;
mod moment;
mod notice;
mod path;
mod settings;
mod state;
mod store;
mod tray;

#[cfg(test)]
mod store_tests;
#[cfg(test)]
mod test_disk;

pub use kept::{List, Other};
pub use moment::Moment;
pub use notice::{Document, Held, Notice, Trouble, Unsaved, Used};
pub use settings::{
    Accent, Accessibility, Advanced, Appearance, Commits, Dates, Diffs, GitProgram, Integrations, Motion, Notifications, OnSwitch,
    OwnProgram, Program, Prompts, Settings, TabWidth, TextSize, Theme,
};
pub use state::{AccountChoice, Draft, ForkUse, NewTag, Panes, SavedAccount, SavedRepository, State, Trust, WindowPlace};
pub use store::{OpenError, Opened, Store};
