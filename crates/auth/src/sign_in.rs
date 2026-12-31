//! One sign-in, from the address for the browser to an account.

use std::{fmt, pin::Pin};

use asya_for_git_model::{Account, Host, ServiceKind};
use secrecy::ExposeSecret as _;
use tokio::sync::oneshot;
use tokio_util::sync::CancellationToken;
use url::Url;

use crate::{
    AuthError, Client, Server, Web,
    answer::{Answer, Expected},
    device::Device,
    grant::Grant,
    listener::Listener,
    oauth::{self, Fresh},
    pkce::{Pkce, State},
    registrations::callback_path,
    scopes, who,
};

/// How long the browser may take, in seconds.
const PATIENCE: u64 = 600;

type Work = Pin<Box<dyn Future<Output = Result<SignedIn, AuthError>> + Send>>;

/// A sign-in that waits for the user. Dropping it ends it and closes its port.
pub struct SignIn {
    server: Server,
    address: Url,
    code: Option<String>,
    stop: CancellationToken,
    work: Work,
}

/// A code for the user to confirm in the browser.
///
/// The interface shows both, always: whoever is talked into typing a code at one server that another one gave signs a stranger in there. Beside the
/// code stands for which server it is, and that it belongs nowhere else.
#[derive(Clone, Copy, PartialEq, Eq)]
pub struct DeviceCode<'a> {
    /// To show large and to copy: `WDJB-MJHT`.
    pub text: &'a str,
    /// The server that gave it, and the only one where it may be typed.
    pub server: &'a Host,
}

impl fmt::Debug for DeviceCode<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DeviceCode").field("server", &self.server).finish_non_exhaustive()
    }
}

/// Stops a sign-in from elsewhere, such as the "Cancel" of its window.
#[derive(Debug, Clone)]
pub struct Stop(CancellationToken);

impl Stop {
    /// Stops it: [`SignIn::finish`] ends with [`AuthError::Cancelled`].
    pub fn stop(&self) {
        self.0.cancel();
    }
}

/// Somebody signed in. [`crate::Accounts::add`] keeps it; dropped without that, its tokens are taken back where the service does that.
#[derive(Debug)]
pub struct SignedIn {
    pub(crate) account: Account,
    pub(crate) given: Unclaimed,
}

/// Tokens nobody keeps yet. Dropping them gives them back, so that a sign-in that is stopped or fails leaves none behind at the service.
pub(crate) struct Unclaimed {
    web: Web,
    server: Server,
    /// None once somebody keeps them.
    grant: Option<Grant>,
}

impl Unclaimed {
    /// Without the user's name: nobody asked for it yet.
    fn new(web: &Web, server: &Server, client: &Client, fresh: Fresh, redirect: Option<String>) -> Self {
        let grant = Grant::new(String::new(), fresh, client.clone(), redirect);
        Self { web: web.clone(), server: server.clone(), grant: Some(grant) }
    }

    /// Whoever takes them looks after them from now on.
    pub(crate) fn claim(mut self) -> Option<Grant> {
        self.grant.take()
    }
}

impl Drop for Unclaimed {
    fn drop(&mut self) {
        if let Some(grant) = self.grant.take() {
            oauth::give_back(&self.web, &self.server, grant);
        }
    }
}

impl fmt::Debug for Unclaimed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Unclaimed([hidden])")
    }
}

impl SignedIn {
    /// Who.
    #[must_use]
    pub fn account(&self) -> &Account {
        &self.account
    }
}

impl SignIn {
    /// Begins one. What comes back says what to show; then the browser is opened at [`Self::address`] and [`Self::finish`] waited for.
    ///
    /// # Errors
    /// If the server needs the application's secret and there is none, can't be reached or refuses, or if the port for the browser's answer is
    /// taken: by another program, or ([`AuthError::AnotherSignIn`]) by a sign-in that was neither finished nor dropped.
    pub async fn start(web: &Web, server: &Server, client: &Client) -> Result<Self, AuthError> {
        if server.needs_client_secret() && client.secret().is_none() {
            return Err(AuthError::NeedsClientSecret);
        }
        let (web, server, client) = (web.clone(), server.clone(), client.clone());
        match server.kind() {
            ServiceKind::GitHub => Self::by_code(web, server, client).await,
            ServiceKind::GitLab | ServiceKind::Bitbucket | ServiceKind::BitbucketDataCenter => Self::by_redirect(web, server, client).await,
        }
    }

    /// The address for the system's browser. It has no secret of ours in it, but belongs to this sign-in alone.
    #[must_use]
    pub fn address(&self) -> &Url {
        &self.address
    }

    /// The code to show, if the service has the user type one, with the server that has to stand beside it.
    #[must_use]
    pub fn code(&self) -> Option<DeviceCode<'_>> {
        self.code.as_deref().map(|text| DeviceCode { text, server: self.server.host() })
    }

    /// Something to stop it with, while [`Self::finish`] waits.
    #[must_use]
    pub fn stopper(&self) -> Stop {
        Stop(self.stop.clone())
    }

    /// Waits for the user and gets the tokens and the account.
    ///
    /// # Errors
    /// [`AuthError::Cancelled`], [`AuthError::Denied`] and [`AuthError::Expired`] for what the user did or didn't do; the others for what went
    /// wrong.
    pub async fn finish(self) -> Result<SignedIn, AuthError> {
        tokio::select! {
            biased;
            () = self.stop.cancelled() => Err(AuthError::Cancelled),
            result = self.work => result,
        }
    }

    async fn by_code(web: Web, server: Server, client: Client) -> Result<Self, AuthError> {
        let device = Device::begin(&web, &server, &client, scopes(server.kind())).await?;
        let (address, code, at) = (device.address.clone(), Some(device.code.clone()), server.clone());
        let work = Box::pin(async move {
            let fresh = device.wait(&web, &server, &client).await?;
            let given = Unclaimed::new(&web, &server, &client, fresh, None);
            complete(&web, &server, given).await
        });
        Ok(Self { server: at, address, code, stop: CancellationToken::new(), work })
    }

    async fn by_redirect(web: Web, server: Server, client: Client) -> Result<Self, AuthError> {
        let turn = web.turn().await?;
        let (state, pkce) = (State::new()?, Pkce::new()?);
        let expected = Expected { path: callback_path(&server), state: state.clone(), issuer: server.host().url() };
        let listener = Listener::open(web.callback_port(), expected).await?;
        let redirect = listener.address();
        let mut address =
            Url::parse(&web.addresses(&server).authorize()).map_err(|_| AuthError::Unexpected("an address that can't be read"))?;
        {
            let mut query = address.query_pairs_mut();
            query
                .append_pair("client_id", client.id())
                .append_pair("response_type", "code")
                .append_pair("redirect_uri", &redirect)
                .append_pair("state", state.text())
                // Bitbucket Cloud doesn't write about these two; a server passes over what it doesn't know (RFC 6749 §3.1).
                .append_pair("code_challenge", &pkce.challenge())
                .append_pair("code_challenge_method", "S256");
            // Bitbucket Cloud takes them from the registration.
            if server.kind() != ServiceKind::Bitbucket {
                query.append_pair("scope", &scopes(server.kind()).join(" "));
            }
        }
        let at = server.clone();
        let work = Box::pin(async move {
            // Nobody else waits for the browser before this one is over.
            let _turn = turn;
            let answer = tokio::time::timeout(web.seconds(PATIENCE), listener.answer()).await.map_err(|_| AuthError::Expired)??;
            let code = match answer {
                Answer::Code(code) => code,
                Answer::Refused(word) if word == "access_denied" => return Err(AuthError::Denied),
                Answer::Refused(word) => return Err(AuthError::Refused(word)),
                Answer::OtherServer => return Err(AuthError::OtherServer),
            };
            // On its own: once this is sent the service may have made tokens, and only who sees its answer can take them back.
            let (sender, given) = oneshot::channel();
            let (with, of) = (web.clone(), server.clone());
            web.tasks().spawn(async move {
                let fields = [
                    ("grant_type", "authorization_code"),
                    ("code", code.expose_secret()),
                    ("redirect_uri", redirect.as_str()),
                    ("code_verifier", pkce.verifier()),
                ];
                let answer = oauth::ask(&with, &of, &client, &fields).await;
                let answer = answer.map(|fresh| Unclaimed::new(&with, &of, &client, fresh, Some(redirect)));
                // Stopped meanwhile: what comes back unread is dropped here, and so given back.
                drop(sender.send(answer));
            });
            let given = given.await.map_err(|_| AuthError::Cancelled)??;
            complete(&web, &server, given).await
        });
        Ok(Self { server: at, address, code: None, stop: CancellationToken::new(), work })
    }
}

/// Asks whose tokens these are.
async fn complete(web: &Web, server: &Server, mut given: Unclaimed) -> Result<SignedIn, AuthError> {
    let grant = given.grant.as_mut().ok_or(AuthError::SignInAgain)?;
    let account = who::who(web, server, &grant.access).await.map_err(|error| match error {
        AuthError::SignInAgain => AuthError::Unexpected("the service does not take the token it just gave"),
        error => error,
    })?;
    grant.login.clone_from(&account.login);
    Ok(SignedIn { account, given })
}

impl fmt::Debug for SignIn {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        // Neither the code nor the address: whoever has them could take part.
        f.debug_struct("SignIn").field("server", &self.server).finish_non_exhaustive()
    }
}
