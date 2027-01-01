//! What the app was started for: a folder or an address. Anybody can have written an address, so it never does more than open what is in the list already
//! or ask.

use std::path::{Path, PathBuf};

use asya_for_git_model::{Failure, FailureKind, RemoteAddress, RepositoryId, Transport};
use asya_for_git_store::SavedRepository;
use asya_for_git_system::single::{Request, SCHEME};
use url::Url;

use crate::{Core, lock};

/// What is to be shown for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Arrival {
    /// Nothing but the window.
    Show,
    /// This repository of the list: [`Core::open`].
    Open(RepositoryId),
    /// There is no repository in this folder: the dialog that offers to create one.
    NoRepository(PathBuf),
    /// It is not in the list: the dialog for cloning, with this address in it. Nothing is cloned before the user says so.
    Clone(RemoteAddress),
}

/// The address of a repository in an address that was handed over: itself, or what `asya-for-git://open?url=…` names. Only HTTPS, without anything that was
/// hidden in it.
fn repository_in(text: &str) -> Option<RemoteAddress> {
    let url = Url::parse(text).ok()?;
    let inner = match url.scheme() {
        SCHEME if url.host_str() == Some("open") => {
            let mut named = url.query_pairs().filter(|(name, _)| name == "url");
            let (_, inner) = named.next()?;
            // Of two it is not clear which one is meant.
            if named.next().is_some() {
                return None;
            }
            inner.into_owned()
        }
        SCHEME => return None,
        _ => text.to_owned(),
    };
    let address = RemoteAddress::parse(&inner).ok()?;
    let is_good = address.transport() == Transport::Https && !address.had_secret() && address.repository().len() >= 2;
    is_good.then_some(address)
}

impl Core {
    /// What to show for a request of the system or of a later start.
    ///
    /// # Errors
    /// `Unknown` with a sentence for an address that names no repository; what `git` says of a folder.
    pub async fn arrived(&self, request: Request) -> Result<Arrival, Failure> {
        match request {
            Request::Show => Ok(Arrival::Show),
            Request::OpenFolder(folder) => self.of_folder(&folder).await,
            Request::OpenAddress(text) => {
                let sentence = "This address names no repository that can be opened.";
                let address = repository_in(&text).ok_or_else(|| Failure::with_details(FailureKind::Unknown, sentence))?;
                Ok(self.with_address(&address).map_or(Arrival::Clone(address), Arrival::Open))
            }
        }
    }

    async fn of_folder(&self, folder: &Path) -> Result<Arrival, Failure> {
        match self.add(folder).await {
            Ok(id) => Ok(Arrival::Open(id)),
            Err(failure) if matches!(failure.kind, FailureKind::RepositoryGone(_)) => Ok(Arrival::NoRepository(folder.to_owned())),
            Err(failure) => Err(failure),
        }
    }

    /// The repository of the list that comes from this address, as far as they were looked at: [`Core::look_at_all`].
    #[must_use]
    pub fn with_address(&self, address: &RemoteAddress) -> Option<RepositoryId> {
        let state = self.0.parts.store.state();
        let facts = lock(&self.0.facts);
        let is_it =
            |id: &RepositoryId| facts.get(id).and_then(|facts| facts.remote.as_ref()).is_some_and(|known| known.same_repository(address));
        // In the order of the list, so that it is the same one each time.
        state.repositories().iter().map(SavedRepository::id).find(is_it)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_repository_over_https_is_taken() {
        let https = RemoteAddress::parse("https://github.com/harbour/lamp").unwrap();
        for good in ["https://github.com/harbour/lamp", "asya-for-git://open?url=https%3A%2F%2Fgithub.com%2Fharbour%2Flamp"] {
            assert_eq!(repository_in(good).as_ref(), Some(&https), "{good}");
        }
        for bad in [
            "https://github.com/",
            "https://mara:secret@github.com/harbour/lamp",
            "asya-for-git://open",
            "asya-for-git://open?url=ssh%3A%2F%2Fgit%40github.com%2Fharbour%2Flamp",
            "asya-for-git://open?url=%2Fetc%2Fsecret",
            "asya-for-git://open?url=--upload-pack%3Dtouch",
            "asya-for-git://open?url=https%3A%2F%2Fa.example%2Fb%2Fc&url=https%3A%2F%2Fd.example%2Fe%2Ff",
            "asya-for-git://delete?url=https%3A%2F%2Fgithub.com%2Fharbour%2Flamp",
        ] {
            assert_eq!(repository_in(bad), None, "{bad}");
        }
    }
}
