//! GitHub, GitLab, Bitbucket Cloud and Bitbucket Data Center behind one interface (docs/ARCHITECTURE.md §8).
//!
//! [`connect`] gives the [`Service`] of an account. What it can't do, its [`Capabilities`](asya_for_git_model::Capabilities) say beforehand;
//! nobody has to ask which service it is.
//!
//! Every call goes through one layer ([`Network`]): HTTPS only, a token to the API of its own server only, no redirect followed, limits on
//! time, size and number, and the limits of each service obeyed. A call is stopped by dropping its future. Everything runs inside a Tokio
//! runtime.
//!
//! What the services answer is written by strangers. It is handed on as text and never followed, rendered or run here; addresses in it are
//! given out only as `https`, and those that name the service only if they lie there.

mod api;
mod bitbucket;
mod cache;
mod data_center;
#[cfg(fuzzing)]
#[doc(hidden)]
pub mod fuzzing;
mod github;
mod gitlab;
mod glob;
mod interface;
mod limits;
mod links;
mod network;
mod page;
mod picture;
mod reading;
mod text;
mod time;

use std::sync::Arc;

use asya_for_git_auth::Accounts;
use asya_for_git_model::{Account, Failure, ServiceKind};

pub use interface::{Answer, Checks, Place, Service, Source, Talk};
pub use network::Network;
pub use page::{Mark, Page};
pub use picture::Picture;

/// The service of an account.
///
/// # Errors
/// If the address of its server can't be one.
pub fn connect(network: &Network, accounts: &Arc<Accounts>, account: &Account) -> Result<Arc<dyn Service>, Failure> {
    let api = api::Api::new(network, accounts, account)?;
    Ok(match account.id.service {
        ServiceKind::GitHub => Arc::new(github::GitHub::new(api)),
        ServiceKind::GitLab => Arc::new(gitlab::GitLab::new(api)),
        ServiceKind::Bitbucket => Arc::new(bitbucket::Bitbucket::new(api)),
        ServiceKind::BitbucketDataCenter => Arc::new(data_center::DataCenter::new(api)),
    })
}
