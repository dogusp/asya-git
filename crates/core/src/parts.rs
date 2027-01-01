//! What the core is made of: everything that reaches out of this program is handed in, so that a test can put something else in its place.

use std::{ffi::OsString, future::Future, ops::Deref, path::PathBuf, pin::Pin, sync::Arc};

use asya_for_git_auth::Web;
use asya_for_git_git::Install;
use asya_for_git_model::{Failure, FailureKind};
use asya_for_git_services::Network;
use asya_for_git_store::Store;
use asya_for_git_system::{
    programs,
    secrets::{self, SecretStore},
    trash::{self, Outcome},
};

use crate::{Event, Versions};

/// Hears every [`Event`], on whichever thread it happens: in the app a `Hub`. It must not wait, and must not call the core.
pub type Tell = Arc<dyn Fn(Event) + Send + Sync>;

/// Moves whole paths to the trash and says what became of each.
pub type Trash = Arc<dyn Fn(Vec<PathBuf>) -> Pin<Box<dyn Future<Output = Outcome> + Send>> + Send + Sync>;

/// The store, as the app or a test has it.
#[derive(Clone)]
pub enum Shelf {
    /// One that is there until the program ends.
    Lasting(&'static Store),
    /// One that goes with its last owner.
    Shared(Arc<Store>),
}

impl Deref for Shelf {
    type Target = Store;

    fn deref(&self) -> &Store {
        match self {
            Self::Lasting(store) => store,
            Self::Shared(store) => store,
        }
    }
}

impl From<&'static Store> for Shelf {
    fn from(store: &'static Store) -> Self {
        Self::Lasting(store)
    }
}

impl From<Arc<Store>> for Shelf {
    fn from(store: Arc<Store>) -> Self {
        Self::Shared(store)
    }
}

/// All of it.
#[derive(Clone)]
pub struct Parts {
    /// Settings and state.
    pub store: Shelf,
    /// The `git` that runs while the user chose none: empty for that of the system, or the one that came with the app. What the app changed in its
    /// own environment belongs into [`Install::of_the_user`].
    pub install: Install,
    /// `asya-for-git-helper`, by its whole path. None: nobody can be asked, and only the user's own setup answers.
    pub helper: Option<PathBuf>,
    /// Where tokens and passphrases are.
    pub secrets: Arc<dyn SecretStore>,
    /// The way to sign in.
    pub web: Web,
    /// The way to the services.
    pub network: Network,
    /// The way to the page of releases.
    pub versions: Versions,
    /// The trash.
    pub trash: Trash,
    /// Who hears what happens.
    pub tell: Tell,
}

impl Parts {
    /// Those of this computer. `changed` is what the app changed in its environment (`environment::of_the_user` of the app): `git`, the editor and every
    /// other program that is started gets it as the user has it.
    ///
    /// # Errors
    /// If the system lets no secure connection be made.
    pub fn of_this_computer(
        store: impl Into<Shelf>,
        bundled: Option<Install>,
        changed: &[(&'static str, Option<OsString>)],
        tell: Tell,
    ) -> Result<Self, Failure> {
        programs::use_environment_of_the_user(changed.iter().map(|(name, value)| (*name, value.clone())));
        let of_the_user = changed.iter().map(|(name, value)| ((*name).to_owned(), value.clone())).collect();
        Ok(Self {
            store: store.into(),
            install: Install { of_the_user, ..bundled.unwrap_or_default() },
            helper: helper(),
            secrets: secrets::system(),
            web: Web::new().map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))?,
            network: Network::new()?,
            versions: Versions::new()?,
            trash: Arc::new(|paths| Box::pin(trash::to_trash(paths))),
            tell,
        })
    }
}

/// The helper stands beside the app in every package.
fn helper() -> Option<PathBuf> {
    let name = format!("asya-for-git-helper{}", std::env::consts::EXE_SUFFIX);
    let helper = std::env::current_exe().ok()?.parent()?.join(name);
    if helper.is_file() {
        return Some(helper);
    }
    tracing::error!("the helper is not beside the app, so git can't ask for a sign-in");
    None
}
