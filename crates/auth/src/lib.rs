//! Signing in at GitHub, GitLab and Bitbucket, and the tokens that come of it.
//!
//! Only in the system's browser (docs/ARCHITECTURE.md §7): nothing here takes a token, password or key from anybody. A [`SignIn`] says which
//! address to open and which code to show, and ends in an account. [`Accounts`] keeps its tokens in the system's credential store, renews
//! them, and gives them out for their own server only.
//!
//! This crate opens no browser. Everything runs inside a Tokio runtime.

mod accounts;
mod answer;
mod device;
mod error;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzzing;
mod grant;
mod listener;
mod oauth;
mod pkce;
mod registrations;
mod server;
mod sign_in;
mod token;
mod web;
mod who;

pub use accounts::{Accounts, Kept, Pass, Revoked};
pub use error::AuthError;
pub use registrations::{CALLBACK_PORT, Client, callback_address, scopes};
pub use server::Server;
pub use sign_in::{DeviceCode, SignIn, SignedIn, Stop};
pub use token::Token;
pub use web::Web;
