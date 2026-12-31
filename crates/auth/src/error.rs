//! What can go wrong with a sign-in.

use std::time::Duration;

use asya_for_git_model::{Failure, FailureKind, Host};
use asya_for_git_system::secrets::SecretStoreError;

/// Why there is no sign-in or no token. No text in it comes from a secret, an address with one, or a server's free text.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    /// This build has no application id for the public service.
    #[error("Asya for Git is not registered at {0} in this build")]
    NotRegistered(&'static str),
    /// The application id or secret of an own server can't be one.
    #[error("this is not the id of an application")]
    BadClient,
    /// The service has no servers of one's own.
    #[error("{0} has no servers of one's own")]
    NoOwnServers(&'static str),
    /// The server gives tokens only to an application that shows its secret, and none was given.
    #[error("this server also needs the secret of the application its administrator registered")]
    NeedsClientSecret,
    /// The user stopped it here.
    #[error("the sign-in was stopped")]
    Cancelled,
    /// The user said no in the browser.
    #[error("the sign-in was refused in the browser")]
    Denied,
    /// Nobody finished it in time.
    #[error("the sign-in took too long")]
    Expired,
    /// Another sign-in is waiting for the browser. One at a time: they would share the port the browser comes back to.
    #[error("another sign-in is still waiting for the browser")]
    AnotherSignIn,
    /// The answer names another server than the one of this sign-in, so it was not used: somebody mixed two of them up on purpose.
    #[error("the answer of the browser came from another server")]
    OtherServer,
    /// Another program has the port the service sends the browser back to.
    #[error("another program uses port {0} of this computer, which the answer of the browser needs")]
    PortTaken(u16),
    /// The system gave no port for the browser's answer.
    #[error("this computer does not let the answer of the browser in ({0})")]
    NoListener(std::io::ErrorKind),
    /// The system gave no random numbers.
    #[error("the system gave no random numbers")]
    NoRandomNumbers,
    /// The TLS library could not be started.
    #[error("no secure connection can be made on this computer")]
    NoTls,
    /// The server did not answer.
    #[error("the server did not answer")]
    Offline,
    /// No secure connection: most often a certificate that this computer does not trust.
    #[error("the server's certificate can't be trusted")]
    Certificate,
    /// The server asks for patience, and may say how long.
    #[error("the server asks us to wait")]
    Wait(Option<Duration>),
    /// The server has trouble of its own: its status.
    #[error("the server has trouble (status {0})")]
    Trouble(u16),
    /// The service said no, in one of the words of OAuth, such as `device_flow_disabled`.
    #[error("the service refused: {0}")]
    Refused(String),
    /// The answer is none that this service gives; often there is another service at that address.
    #[error("the server answered something unexpected: {0}")]
    Unexpected(&'static str),
    /// There is no sign-in, or it counts no longer. The account and everything else stays.
    #[error("sign in again")]
    SignInAgain,
    /// The address belongs to another server than the account.
    #[error("the address belongs to another server than the account")]
    NotItsServer,
    /// The system's credential store is not there.
    #[error("the system's credential store is not there")]
    StoreUnavailable,
    /// The system's credential store stayed locked or said no.
    #[error("the system's credential store was not opened")]
    StoreDenied,
    /// The credential store failed: its words.
    #[error("the system's credential store failed: {0}")]
    Store(String),
}

impl AuthError {
    /// What the interface is told, for an account or sign-in at this server.
    #[must_use]
    pub fn failure(&self, host: &Host) -> Failure {
        let kind = match self {
            Self::Cancelled => FailureKind::Cancelled,
            Self::Offline => FailureKind::Offline,
            Self::Certificate => FailureKind::Certificate(host.name().to_owned()),
            Self::Wait(time) => FailureKind::Wait(time.unwrap_or(Duration::from_mins(1)).as_secs()),
            Self::Trouble(status) => FailureKind::ServiceTrouble(*status),
            Self::SignInAgain | Self::Denied | Self::Expired | Self::NotItsServer => FailureKind::SignIn(host.name().to_owned()),
            _ => FailureKind::Unknown,
        };
        Failure::with_details(kind, self.to_string())
    }
}

impl From<SecretStoreError> for AuthError {
    fn from(error: SecretStoreError) -> Self {
        match error {
            SecretStoreError::Unavailable => Self::StoreUnavailable,
            SecretStoreError::Denied => Self::StoreDenied,
            SecretStoreError::Other(text) => Self::Store(text),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_interface_gets_a_way_out() {
        let host = Host::parse("git.example:8443").unwrap();
        for (error, kind) in [
            (AuthError::SignInAgain, FailureKind::SignIn("git.example".to_owned())),
            (AuthError::Offline, FailureKind::Offline),
            (AuthError::Wait(Some(Duration::from_secs(7))), FailureKind::Wait(7)),
            (AuthError::Wait(None), FailureKind::Wait(60)),
            (AuthError::Trouble(502), FailureKind::ServiceTrouble(502)),
            (AuthError::Certificate, FailureKind::Certificate("git.example".to_owned())),
            (AuthError::PortTaken(1), FailureKind::Unknown),
        ] {
            let failure = error.failure(&host);
            assert_eq!(failure.kind, kind);
            assert_eq!(failure.details, error.to_string());
        }
    }

    #[test]
    fn errors_of_the_store_keep_their_kind() {
        assert_eq!(AuthError::from(SecretStoreError::Unavailable), AuthError::StoreUnavailable);
        assert_eq!(AuthError::from(SecretStoreError::Denied), AuthError::StoreDenied);
        assert_eq!(AuthError::from(SecretStoreError::Other("full".to_owned())), AuthError::Store("full".to_owned()));
    }
}
