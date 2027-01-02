//! The app Asya for Git: the window, the bridge between Qt and the core, and all that is drawn. What it does with repositories is in `crates/`.
//!
//! | Module | What |
//! | --- | --- |
//! | [`desk`] | what there is once: settings, state, commands, news for the window |
//! | [`commands`] | what can be done from menus and by keys |
//! | [`open`] | the core, and the repository that is open: where every screen begins |
//! | [`doing`] | what changes the open repository, and how it ended |
//! | [`questions`] | the dialog for what the user has to decide |
//! | `asked` | the dialogs for what `ssh` and `git` ask while they run |
//! | [`notices`] | the banner and the dialog for something that went wrong |
//! | [`diff`] | the diff view: which file it shows, its rows, what is chosen, selected and found |
//! | `history` | the tab "History": what is chosen, searching, comparing with a branch |
//! | [`asking`], [`hub`], [`rows`] | what the objects behind the screens are made of: questions, events, lists |
//! | [`arrivals`], [`ending`] | what the app was started for, and what is waited for at its end |
//! | [`running`] | what writes at the moment, which the window does not close over |
//! | [`environment`] | what is kept from Qt, and belongs back into the programs the user starts |
//! | [`terminal_command`] | the command for the terminal, where no package brings it |
//! | [`pictures`] | pictures of people |
//! | `bridge` | the objects QML sees |

mod adding;
pub mod arrivals;
mod asked;
pub mod asking;
mod at_service;
mod branching;
mod bridge;
mod changing;
pub mod commands;
mod committing;
pub mod desk;
pub mod diff;
pub mod doing;
pub mod ending;
pub mod environment;
mod history;
pub mod hub;
mod items;
mod kept;
mod listed;
mod log;
mod look;
mod mentions;
pub mod notices;
pub mod open;
mod pages;
mod picking;
pub mod pictures;
mod possible;
mod preferences;
mod previewing;
pub mod questions;
pub mod rows;
pub mod running;
mod shown;
mod signing;
mod start;
mod stashing;
mod syncing;
pub mod system;
mod tags;
mod telling;
pub mod terminal_command;
mod window;

pub use start::run;
