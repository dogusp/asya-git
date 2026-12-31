//! Watches a repository: its working tree and its Git folders, whoever changes them. What comes out are calm events that say what kind of thing
//! changed, never which file: whoever hears one reads the repository again (docs/ARCHITECTURE.md §4).
//!
//! **What the system can do.** macOS and Windows tell of a whole tree at the price of one watch. Linux wants a watch for every folder, and the
//! user has a limited number of them for all programs together. So there only folders are watched that `git` does not ignore, the folders of the
//! Git folder first, then those nearest to the root, and never more than a part of what the user has ([`Options::most_folders`]). For what is
//! left over, and where the system tells nothing or not all, as on network drives, [`Event::Poll`] says now and then that it is time to look.
//!
//! **Order.** A folder is watched before it is looked into, so what comes into it is either found or heard of. New folders are watched before their
//! event goes out: what is written before that is in the reading that follows the event, and what comes later has an event of its own.
//!
//! Contents of files are never read. Where nothing changes nothing runs: one thread of the system's watcher sleeps.

mod calm;
mod ears;
mod event;
mod eyes;
mod folders;
mod place;
mod shared;
mod system;
mod watch;

pub use event::{Changes, Event, Reach, Why};
pub use place::Layout;
pub use shared::Hold;
pub use watch::{Events, Ignores, Options, StartError, Watch, start};
