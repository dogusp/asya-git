//! The tokens of everybody who is signed in: kept in the system's credential store, renewed in time, and given out for their own server only.

use std::{
    collections::HashMap,
    fmt,
    sync::{Arc, Mutex as StdMutex, PoisonError},
    time::{Duration, SystemTime},
};

use asya_for_git_model::{Account, AccountId, RemoteAddress, ServiceKind};
use asya_for_git_system::secrets::SecretStore;
use reqwest::header::HeaderValue;
use tokio::{
    sync::{Mutex, OwnedMutexGuard},
    task::JoinHandle,
    time::Instant,
};
use url::Url;

use crate::{
    AuthError, Client, Server, SignedIn, Token, Web,
    grant::Grant,
    oauth::{self, Refusal},
    who,
};

/// How soon a sign-in that could not be stored is tried again, in seconds: twice as long after every failure…
const STORE_AGAIN: u64 = 60;
/// …up to this, and at once this long when the user said no: every try may show them the system's question.
const STORE_LATEST: u64 = 3600;
/// How long a service is left alone that asked for patience and didn't say how much.
const PATIENCE: Duration = Duration::from_mins(1);

/// The credential store may ask the user to unlock it, so it gets some time, but a stuck one must not hold up a token that is already here.
const STORE: Duration = Duration::from_mins(2);

/// Where a sign-in is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kept {
    /// In the system's credential store.
    InStore,
    /// In memory only, until the app closes. The user is told.
    UntilExit,
}

/// What became of the tokens at the service when somebody signed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Revoked {
    /// They count no longer.
    Yes,
    /// The service offers no way for that: the user can take the app's access back in its settings, else the tokens end by themselves.
    NotOffered,
    /// It did not work, for instance offline. What to do is the same.
    Failed,
}

/// A name and a token for one question of `git` or one call of an API.
#[derive(Debug, Clone)]
pub struct Pass {
    user: String,
    token: Token,
}

impl Pass {
    /// The user name for `git`.
    #[must_use]
    pub fn user(&self) -> &str {
        &self.user
    }

    /// The token, which `git` takes as the password.
    #[must_use]
    pub fn token(&self) -> &Token {
        &self.token
    }

    /// The value of `Authorization` for the API. It is marked so that no log shows it.
    ///
    /// # Errors
    /// Never for a token that came from here; the type of a header wants it.
    pub fn authorization(&self) -> Result<HeaderValue, AuthError> {
        let mut value = HeaderValue::from_str(&format!("Bearer {}", self.token.expose()))
            .map_err(|_| AuthError::Unexpected("a token that can't be sent"))?;
        value.set_sensitive(true);
        Ok(value)
    }
}

/// Everybody who is signed in. Only the tokens are here: the list of accounts stands in the app's own state.
pub struct Accounts {
    ways: Arc<Ways>,
    slots: StdMutex<HashMap<AccountId, Arc<Mutex<Slot>>>>,
}

struct Ways {
    web: Web,
    store: Arc<dyn SecretStore>,
}

/// One account. Its lock is held while a token is renewed, so that this happens once at a time.
#[derive(Default)]
struct Slot {
    /// The store was asked.
    is_loaded: bool,
    /// The service said for good that the tokens count no longer.
    is_over: bool,
    grant: Option<Grant>,
    /// The store doesn't have this grant.
    unstored: Option<Unstored>,
    /// The service wants to be left alone until then.
    quiet_until: Option<Instant>,
    /// Held by whoever writes or deletes in the store, so that nothing old comes after something new. Taken after the slot's own lock, never before.
    writing: Arc<Mutex<()>>,
}

/// When a grant that could not be stored is tried again.
#[derive(Clone, Copy)]
struct Unstored {
    at: Instant,
    /// The seconds that were waited for it.
    waited: u64,
}

impl Slot {
    fn kept(&self) -> Kept {
        if self.unstored.is_none() { Kept::InStore } else { Kept::UntilExit }
    }
}

impl Accounts {
    /// With the tokens in this store.
    #[must_use]
    pub fn new(web: Web, store: Arc<dyn SecretStore>) -> Self {
        Self { ways: Arc::new(Ways { web, store }), slots: StdMutex::default() }
    }

    /// Keeps a new sign-in, or a newer one of the same account, whose old tokens are then taken back where the service does that.
    ///
    /// # Errors
    /// Only if the runtime is shutting down. A store that fails is no error: the answer says that the sign-in lasts until the app closes.
    pub async fn add(&self, signed_in: SignedIn) -> Result<Kept, AuthError> {
        let SignedIn { account, given } = signed_in;
        let mut slot = self.lock(&account.id).await;
        let ways = Arc::clone(&self.ways);
        whole(self.ways.web.tasks().spawn(async move {
            if let Err(error) = slot.load(&ways, &account.id).await {
                // Then an older one, if there is any, ends by itself. Whether the new one is stored is told below.
                tracing::debug!(%error, "an older sign-in could not be read");
            }
            let grant = given.claim().ok_or(AuthError::SignInAgain)?;
            let old = slot.grant.replace(grant).filter(|old| slot.grant.as_ref().is_none_or(|new| !new.shares_with(old)));
            slot.is_loaded = true;
            slot.is_over = false;
            slot.quiet_until = None;
            ways.store(&account.id, &mut slot).await;
            if let Some(old) = old {
                oauth::give_back(&ways.web, &Server::of(&account.id), old);
            }
            Ok(slot.kept())
        }))
        .await
    }

    /// Where the account's sign-in is kept.
    ///
    /// # Errors
    /// [`AuthError::SignInAgain`] if there is none; otherwise what the store said.
    pub async fn kept(&self, account: &AccountId) -> Result<Kept, AuthError> {
        let mut slot = self.lock(account).await;
        slot.load(&self.ways, account).await?;
        slot.grant.as_ref().ok_or(AuthError::SignInAgain)?;
        Ok(slot.kept())
    }

    /// The application the account signed in with, to sign in again at an own server without asking for it.
    ///
    /// # Errors
    /// [`AuthError::SignInAgain`] if nothing is known of the account; otherwise what the store said.
    pub async fn client(&self, account: &AccountId) -> Result<Client, AuthError> {
        let mut slot = self.lock(account).await;
        slot.load(&self.ways, account).await?;
        slot.grant.as_ref().map(|grant| grant.client.clone()).ok_or(AuthError::SignInAgain)
    }

    /// Name and token for `git` at this remote, for its credential helper.
    ///
    /// # Errors
    /// [`AuthError::NotItsServer`] if the remote is not reached over HTTPS at the account's own host and port; [`AuthError::SignInAgain`] if the
    /// sign-in counts no longer; otherwise what kept a new token away.
    pub async fn for_git(&self, account: &AccountId, remote: &RemoteAddress) -> Result<Pass, AuthError> {
        if !account.host.owns(remote) {
            return Err(AuthError::NotItsServer);
        }
        self.pass(account).await
    }

    /// The token for a call of the API at `url`.
    ///
    /// # Errors
    /// [`AuthError::NotItsServer`] if that is not the API of the account's own server; the others as in [`Self::for_git`].
    pub async fn for_api(&self, account: &AccountId, url: &Url) -> Result<Pass, AuthError> {
        if !self.ways.web.addresses(&Server::of(account)).is_api(url) {
            return Err(AuthError::NotItsServer);
        }
        self.pass(account).await
    }

    /// Where the API of the account's server begins, without a slash at the end: `https://api.github.com`, `https://git.example/api/v4`. Data
    /// Center has several below `…/rest`.
    #[must_use]
    pub fn api(&self, account: &AccountId) -> String {
        self.ways.web.addresses(&Server::of(account)).api()
    }

    /// Tells that the server did not take this pass (401, or `git` asked again). The next question renews the token. Whoever is refused twice in a
    /// row stops and says so, else it would go round for ever.
    pub async fn refused(&self, account: &AccountId, pass: &Pass) {
        let mut slot = self.lock(account).await;
        // Another one may have been told the same already, and the token be a new one.
        if let Some(grant) = slot.grant.as_mut().filter(|grant| grant.access.is_same(&pass.token)) {
            grant.is_refused = true;
        }
    }

    /// Asks the service anew who this is: name, addresses and picture change.
    ///
    /// # Errors
    /// As in [`Self::for_git`].
    pub async fn who(&self, account: &AccountId) -> Result<Account, AuthError> {
        let server = Server::of(account);
        let pass = self.pass(account).await?;
        let found = match who::who(&self.ways.web, &server, &pass.token).await {
            Err(AuthError::SignInAgain) => {
                self.refused(account, &pass).await;
                let pass = self.pass(account).await?;
                who::who(&self.ways.web, &server, &pass.token).await?
            }
            other => other?,
        };
        if found.id != *account {
            return Err(AuthError::Unexpected("the token belongs to somebody else"));
        }
        Ok(found)
    }

    /// Signs out: takes the tokens back at the service where it has a way for that, and deletes them here whatever it says.
    ///
    /// # Errors
    /// If the store did not delete them. They are gone from memory all the same.
    pub async fn sign_out(&self, account: &AccountId) -> Result<Revoked, AuthError> {
        let mut slot = self.lock(account).await;
        let (ways, account) = (Arc::clone(&self.ways), account.clone());
        whole(self.ways.web.tasks().spawn(async move {
            let loaded = slot.load(&ways, &account).await;
            let old = slot.grant.take();
            slot.is_loaded = true;
            slot.is_over = false;
            slot.unstored = None;
            slot.quiet_until = None;
            // Here first: this must not wait for a service that does not answer. A try to store that is under way ends before, or it would bring back
            // what is deleted.
            let deleted = {
                let _turn = slot.writing.lock().await;
                in_time(ways.store.delete(&key(&account))).await
            };
            let revoked = match (old, loaded) {
                (Some(grant), _) => ways.revoke(&account, &grant).await,
                (None, Ok(())) => Revoked::NotOffered,
                (None, Err(_)) => Revoked::Failed,
            };
            deleted.map(|()| revoked)
        }))
        .await
    }

    /// Waits until everything is done that goes on when nobody waits: a renewal whose new pair is not stored yet, tokens that are being taken back.
    /// What could not be stored is tried a last time, unless that would only show the user a question they answered with no.
    ///
    /// The app waits for this before it ends its runtime, with a limit of some seconds, as a service or the store may not answer.
    pub async fn settle(&self) {
        let tasks = self.ways.web.tasks();
        tasks.close();
        tasks.wait().await;
        let slots: Vec<_> = {
            let slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            slots.iter().map(|(account, slot)| (account.clone(), Arc::clone(slot))).collect()
        };
        for (account, slot) in slots {
            let mut slot = slot.lock_owned().await;
            if slot.unstored.is_some_and(|unstored| unstored.waited < STORE_LATEST) {
                self.ways.store(&account, &mut slot).await;
            }
        }
    }

    async fn lock(&self, account: &AccountId) -> OwnedMutexGuard<Slot> {
        let slot = {
            let mut slots = self.slots.lock().unwrap_or_else(PoisonError::into_inner);
            Arc::clone(slots.entry(account.clone()).or_default())
        };
        slot.lock_owned().await
    }

    async fn pass(&self, account: &AccountId) -> Result<Pass, AuthError> {
        let mut slot = self.lock(account).await;
        slot.load(&self.ways, account).await?;
        let grant = slot.grant.as_ref().filter(|_| !slot.is_over).ok_or(AuthError::SignInAgain)?;
        if grant.is_fresh(SystemTime::now()) {
            let pass = pass(account, grant);
            self.store_again(account, &mut slot);
            return Ok(pass);
        }
        // On its own: the old refresh token counts no longer once the service has answered, so the new pair must be stored even if whoever asked
        // has gone meanwhile, such as a push that was stopped.
        let (ways, account) = (Arc::clone(&self.ways), account.clone());
        whole(self.ways.web.tasks().spawn(async move { ways.renew(&account, &mut slot).await })).await
    }

    /// Tries once more to store what could not be stored, when it is time. Whoever asked for a token doesn't wait for it.
    fn store_again(&self, account: &AccountId, slot: &mut OwnedMutexGuard<Slot>) {
        let Some(unstored) = slot.unstored.filter(|unstored| unstored.at <= Instant::now()) else { return };
        let (Some(grant), Ok(turn)) = (slot.grant.clone(), Arc::clone(&slot.writing).try_lock_owned()) else { return };
        // Not again while this one goes on.
        slot.unstored = Some(Unstored { at: Instant::now() + self.ways.web.seconds(unstored.waited), ..unstored });
        let (ways, account, all) = (Arc::clone(&self.ways), account.clone(), Arc::clone(OwnedMutexGuard::mutex(slot)));
        self.ways.web.tasks().spawn(async move {
            let written = ways.write(&account, &grant).await;
            drop(turn);
            let mut slot = all.lock().await;
            // Meanwhile there may be a newer one, or none.
            if slot.grant.as_ref().is_some_and(|now| now.access.is_same(&grant.access)) {
                slot.unstored = ways.unstored(written, Some(unstored));
            }
        });
    }
}

impl fmt::Debug for Accounts {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Accounts").finish_non_exhaustive()
    }
}

impl Slot {
    /// Reads the sign-in from the store, once. A store that failed is asked again the next time.
    async fn load(&mut self, ways: &Ways, account: &AccountId) -> Result<(), AuthError> {
        if self.is_loaded {
            return Ok(());
        }
        let Some(text) = in_time(ways.store.read(&key(account))).await? else {
            self.is_loaded = true;
            return Ok(());
        };
        self.grant = Grant::from_stored(&text);
        self.is_loaded = true;
        if self.grant.is_none() {
            // Left where it is: a later version may have written it.
            tracing::warn!(service = account.service.name(), "what the credential store has for an account is no sign-in of this version");
        }
        Ok(())
    }
}

impl Ways {
    /// Gets new tokens, stores them, and only then gives them out.
    async fn renew(&self, account: &AccountId, slot: &mut Slot) -> Result<Pass, AuthError> {
        let Some(grant) = slot.grant.clone() else { return Err(AuthError::SignInAgain) };
        // It was a little early, so the old one may still do when there is no new one.
        let old = |error| if grant.is_alive(SystemTime::now()) { Ok(pass(account, &grant)) } else { Err(error) };
        let Some(refresh) = &grant.refresh else {
            return old(AuthError::SignInAgain).inspect_err(|_| slot.is_over = true);
        };
        let now = Instant::now();
        if let Some(until) = slot.quiet_until.filter(|until| *until > now) {
            // Rounded up, or nobody would wait for the last second.
            return old(AuthError::Wait(Some(Duration::from_secs((until - now).as_secs() + 1))));
        }
        let server = Server::of(account);
        match oauth::renew(&self.web, &server, &grant.client, refresh, grant.redirect.as_deref()).await {
            Ok(fresh) => {
                let grant = grant.renewed(fresh);
                let pass = pass(account, &grant);
                slot.grant = Some(grant);
                slot.quiet_until = None;
                self.store(account, slot).await;
                Ok(pass)
            }
            Err(refusal) if refusal.is_final() => {
                tracing::info!(service = server.kind().name(), "a sign-in counts no longer");
                // Not asked for a second time with it, while the old token still lasts.
                if let Some(kept) = &mut slot.grant {
                    kept.refresh = None;
                }
                old(AuthError::SignInAgain).inspect_err(|_| slot.is_over = true)
            }
            Err(refusal) => {
                if let Refusal::Other(AuthError::Wait(time)) = &refusal {
                    slot.quiet_until = Some(Instant::now() + self.web.seconds(time.unwrap_or(PATIENCE).as_secs()));
                }
                old(refusal.into())
            }
        }
    }

    /// Stores what the slot has now.
    async fn store(&self, account: &AccountId, slot: &mut Slot) {
        let Some(grant) = &slot.grant else { return };
        let written = {
            let _turn = slot.writing.lock().await;
            self.write(account, grant).await
        };
        slot.unstored = self.unstored(written, None);
    }

    /// When to try again after this, if at all.
    #[allow(clippy::needless_pass_by_value, reason = "the answer of the store ends here")]
    fn unstored(&self, written: Result<(), AuthError>, before: Option<Unstored>) -> Option<Unstored> {
        let waited = match written {
            Ok(()) => return None,
            Err(AuthError::StoreDenied) => STORE_LATEST,
            Err(_) => before.map_or(STORE_AGAIN, |before| (2 * before.waited).min(STORE_LATEST)),
        };
        Some(Unstored { at: Instant::now() + self.web.seconds(waited), waited })
    }

    async fn write(&self, account: &AccountId, grant: &Grant) -> Result<(), AuthError> {
        let label = format!("Asya for Git: {} at {}", grant.login, account.host);
        let text = grant.to_stored();
        let written = in_time(self.store.write(&key(account), &label, &text)).await;
        written.inspect_err(|error| tracing::warn!(%error, "a sign-in is kept in memory only"))
    }

    async fn revoke(&self, account: &AccountId, grant: &Grant) -> Revoked {
        match oauth::revoke(&self.web, &Server::of(account), &grant.client, &grant.tokens()).await {
            Some(Ok(())) => Revoked::Yes,
            None => Revoked::NotOffered,
            Some(Err(error)) => {
                tracing::warn!(%error, "the service did not take a token back");
                Revoked::Failed
            }
        }
    }
}

fn pass(account: &AccountId, grant: &Grant) -> Pass {
    let user = match account.service {
        // docs.gitlab.com/api/oauth2, "Access Git over HTTPS with access token"
        ServiceKind::GitLab => "oauth2".to_owned(),
        // developer.atlassian.com/cloud/bitbucket/rest/intro, "Repository Cloning"
        ServiceKind::Bitbucket => "x-token-auth".to_owned(),
        // The user's own name with the token as the password.
        ServiceKind::GitHub | ServiceKind::BitbucketDataCenter => grant.login.clone(),
    };
    Pass { user, token: grant.access.clone() }
}

/// The name in the credential store.
fn key(account: &AccountId) -> String {
    let service = match account.service {
        ServiceKind::GitHub => "github",
        ServiceKind::GitLab => "gitlab",
        ServiceKind::Bitbucket => "bitbucket",
        ServiceKind::BitbucketDataCenter => "bitbucket-data-center",
    };
    format!("{service}:{}:{}", account.host, account.user)
}

/// Waits for the store, but not for ever.
async fn in_time<T, E: Into<AuthError>>(work: impl Future<Output = Result<T, E>>) -> Result<T, AuthError> {
    match tokio::time::timeout(STORE, work).await {
        Ok(result) => result.map_err(Into::into),
        Err(_) => Err(AuthError::StoreDenied),
    }
}

/// Waits for work that goes on by itself when nobody waits.
async fn whole<T>(work: JoinHandle<Result<T, AuthError>>) -> Result<T, AuthError> {
    match work.await {
        Ok(result) => result,
        Err(error) if error.is_panic() => std::panic::resume_unwind(error.into_panic()),
        // Only when the runtime ends.
        Err(_) => Err(AuthError::Cancelled),
    }
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::Host;

    use super::*;

    #[test]
    fn every_account_has_its_own_key() {
        let account = |service, host: &str, user: &str| AccountId { service, host: Host::parse(host).unwrap(), user: user.to_owned() };
        assert_eq!(key(&account(ServiceKind::GitHub, "github.com", "7")), "github:github.com:7");
        assert_eq!(
            key(&account(ServiceKind::BitbucketDataCenter, "https://git.example:8443/bitbucket/", "7")),
            "bitbucket-data-center:git.example:8443/bitbucket:7"
        );
    }
}
