//! The app Asya for Git: the window, the bridge between Qt and the core, and all that is drawn. What it does with repositories is in `crates/`.
//!
//! | Module | What |
//! | --- | --- |
//! | [`desk`] | what there is once: settings, state, commands, news for the window |
//! | [`commands`] | what can be done from menus and by keys |
//! | [`notices`] | the banner and the dialog for something that went wrong |
//! | [`asking`], [`hub`], [`rows`] | what the objects behind the screens are made of: questions, events, lists |
//! | [`arrivals`], [`ending`] | what the app was started for, and what is waited for at its end |
//! | [`running`] | what writes at the moment, which the window does not close over |
//! | [`environment`] | what is kept from Qt, and belongs back into the programs the user starts |
//! | [`pictures`] | pictures of people |
//! | `bridge` | the objects QML sees |

pub mod arrivals;
pub mod asking;
mod bridge;
pub mod commands;
pub mod desk;
pub mod ending;
pub mod environment;
pub mod hub;
mod log;
mod look;
pub mod notices;
pub mod pictures;
pub mod rows;
pub mod running;
mod start;
pub mod system;
mod window;

pub use start::run;
