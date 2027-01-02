//! Which application we are at each service. The one place where the ids of the public services stand.

use std::fmt;

use asya_for_git_model::ServiceKind;
use secrecy::{ExposeSecret, SecretString};

use crate::{AuthError, Server};

/// The application at github.com, registered on 2027-01-01 with the device flow. Its id is public.
const GITHUB: Option<&str> = Some("Ov23li2wal1PR9bcZl7X");
/// The application at gitlab.com, once it is registered. Its id is public.
const GITLAB: Option<&str> = None;
/// Key and secret of the application at bitbucket.org, once it is registered. Bitbucket gives no token without the secret, so it stands in every
/// copy of the app: it is public, protects nothing, and nothing relies on it (docs/ARCHITECTURE.md §7).
const BITBUCKET: Option<(&str, &str)> = None;

/// The port for services that send the browser only to the address that was registered. Below the ports the systems hand out by themselves
/// (from 32768 on Linux, from 49152 on Windows and macOS), so that it is not taken by chance.
pub const CALLBACK_PORT: u16 = 28417;

/// The address to register at a server as its redirect or callback, which the form for own servers shows to the administrator. GitHub's device
/// flow needs none.
#[must_use]
pub fn callback_address(server: &Server) -> String {
    format!("http://127.0.0.1:{CALLBACK_PORT}{}", callback_path(server))
}

/// The path of that address.
///
/// Every own server has its own. With one for all, a hostile server could send the browser on to gitlab.com with our id there, and we would bring
/// the code and the verifier for it to the hostile one (RFC 9700 §4.4). It does not lie below `/callback` either: Bitbucket takes every address that
/// goes on from the registered one.
pub(crate) fn callback_path(server: &Server) -> String {
    if server.is_public() {
        return "/callback".to_owned();
    }
    let mut path = "/server/".to_owned();
    for byte in server.host().as_str().bytes() {
        // What a path may hold as it is (RFC 3986 §3.3); above all not the brackets of an IPv6 address.
        if byte.is_ascii_alphanumeric() || b"-._~!$&'()*+,;=:@/%".contains(&byte) {
            path.push(char::from(byte));
        } else {
            path.push_str(&format!("%{byte:02X}"));
        }
    }
    path.push_str("/callback");
    path
}

/// What the app asks for, the least that works. Bitbucket takes this from its registration and not from the sign-in.
#[must_use]
pub fn scopes(kind: ServiceKind) -> &'static [&'static str] {
    match kind {
        // `workflow`: pushing files of GitHub Actions. `offline_access`: a token that ends and is renewed, where the server can.
        ServiceKind::GitHub => &["repo", "workflow", "read:org", "user:email", "offline_access"],
        // `api` has reading the profile in it, but not Git over HTTPS.
        ServiceKind::GitLab => &["api", "write_repository"],
        // `repository:admin`: making a repository. `pipeline:write`: running a failed one again.
        ServiceKind::Bitbucket => &["account", "repository:write", "repository:admin", "pullrequest:write", "pipeline:write"],
        // `PROJECT_ADMIN`: making a repository. Nobody can do more with it than their own account may.
        ServiceKind::BitbucketDataCenter => &["REPO_READ", "REPO_WRITE", "PROJECT_ADMIN"],
    }
}

/// An application registered at a server.
#[derive(Clone)]
pub struct Client {
    id: String,
    secret: Option<SecretString>,
}

impl Client {
    /// The one with this id, which is public.
    ///
    /// # Errors
    /// If it can't be an id.
    pub fn new(id: &str) -> Result<Self, AuthError> {
        let id = id.trim();
        if !is_plain(id) {
            return Err(AuthError::BadClient);
        }
        Ok(Self { id: id.to_owned(), secret: None })
    }

    /// With the secret of the *application* (never anybody's token), for servers that insist on one.
    ///
    /// # Errors
    /// If it can't be a secret.
    pub fn with_secret(self, secret: &SecretString) -> Result<Self, AuthError> {
        let secret = secret.expose_secret().trim();
        if !is_plain(secret) {
            return Err(AuthError::BadClient);
        }
        Ok(Self { secret: Some(SecretString::from(secret.to_owned())), ..self })
    }

    /// The one this build has for a public service.
    ///
    /// # Errors
    /// If it is not registered there yet, or the server is somebody's own.
    pub fn built_in(server: &Server) -> Result<Self, AuthError> {
        let missing = AuthError::NotRegistered(server.kind().name());
        if !server.is_public() {
            return Err(missing);
        }
        let (id, secret) = match server.kind() {
            ServiceKind::GitHub => (GITHUB, None),
            ServiceKind::GitLab => (GITLAB, None),
            ServiceKind::Bitbucket => (BITBUCKET.map(|(id, _)| id), BITBUCKET.map(|(_, secret)| secret)),
            ServiceKind::BitbucketDataCenter => (None, None),
        };
        let client = Self::new(id.ok_or(missing)?)?;
        match secret {
            Some(secret) => client.with_secret(&SecretString::from(secret.to_owned())),
            None => Ok(client),
        }
    }

    /// Whether this build offers a sign-in at such a service, on servers of one's own too. A service comes with its registration, since only then it was tried for real.
    #[must_use]
    pub const fn is_offered(kind: ServiceKind) -> bool {
        match kind {
            ServiceKind::GitHub => GITHUB.is_some(),
            ServiceKind::GitLab => GITLAB.is_some(),
            ServiceKind::Bitbucket | ServiceKind::BitbucketDataCenter => BITBUCKET.is_some(),
        }
    }

    /// Its id.
    #[must_use]
    pub fn id(&self) -> &str {
        &self.id
    }

    pub(crate) fn secret(&self) -> Option<&str> {
        self.secret.as_ref().map(ExposeSecret::expose_secret)
    }
}

impl fmt::Debug for Client {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Client").field("id", &self.id).field("has_secret", &self.secret.is_some()).finish()
    }
}

fn is_plain(text: &str) -> bool {
    !text.is_empty() && text.len() <= 512 && text.bytes().all(|byte| byte.is_ascii_graphic())
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::Host;

    use super::*;

    #[test]
    fn what_can_be_no_id_is_refused() {
        for id in ["", "  ", "two words", "line\nbreak", "é", &"a".repeat(513)] {
            assert_eq!(Client::new(id).unwrap_err(), AuthError::BadClient, "{id:?}");
        }
        assert_eq!(Client::new(" Iv1.abc ").unwrap().id(), "Iv1.abc");
        assert_eq!(Client::new("a").unwrap().with_secret(&SecretString::from("a b".to_owned())).unwrap_err(), AuthError::BadClient);
    }

    #[test]
    fn the_secret_does_not_show() {
        let client = Client::new("the-id").unwrap().with_secret(&SecretString::from("the-secret".to_owned())).unwrap();
        assert_eq!(format!("{client:?}"), "Client { id: \"the-id\", has_secret: true }");
        assert_eq!(client.secret(), Some("the-secret"));
    }

    #[test]
    fn own_servers_have_no_built_in_application() {
        let server = Server::own(ServiceKind::GitLab, Host::parse("git.example").unwrap()).unwrap();
        assert_eq!(Client::built_in(&server).unwrap_err(), AuthError::NotRegistered("GitLab"));
    }

    #[test]
    fn a_public_service_is_registered_or_says_that_it_is_not() {
        for (kind, registered) in [
            (ServiceKind::GitHub, GITHUB.is_some()),
            (ServiceKind::GitLab, GITLAB.is_some()),
            (ServiceKind::Bitbucket, BITBUCKET.is_some()),
        ] {
            assert_eq!(Client::is_offered(kind), registered);
            match Client::built_in(&Server::public(kind).unwrap()) {
                Ok(client) => assert!(registered && !client.id().is_empty()),
                Err(error) => {
                    assert!(!registered);
                    assert_eq!(error, AuthError::NotRegistered(kind.name()));
                }
            }
        }
    }

    #[test]
    fn a_data_center_is_offered_with_bitbucket() {
        assert_eq!(Client::is_offered(ServiceKind::BitbucketDataCenter), Client::is_offered(ServiceKind::Bitbucket));
    }

    #[test]
    fn every_own_server_has_an_address_of_its_own() {
        for kind in [ServiceKind::GitLab, ServiceKind::Bitbucket] {
            assert_eq!(callback_address(&Server::public(kind).unwrap()), "http://127.0.0.1:28417/callback");
        }
        let own = |host: &str| callback_address(&Server::own(ServiceKind::GitLab, Host::parse(host).unwrap()).unwrap());
        assert_eq!(own("git.example"), "http://127.0.0.1:28417/server/git.example/callback");
        assert_eq!(own("git.example:8443/gitlab/"), "http://127.0.0.1:28417/server/git.example:8443/gitlab/callback");
        assert_eq!(own("[2001:db8::1]:8443"), "http://127.0.0.1:28417/server/%5B2001:db8::1%5D:8443/callback");
        let hosts = [
            "git.example",
            "git.example.evil.example",
            "git.example:8443",
            "git.example/8443",
            "git.example/callback",
            "git.example:8443/callback",
            "gitlab.com:8443",
        ];
        let mut addresses: Vec<String> = hosts.iter().map(|host| own(host)).collect();
        for address in &addresses {
            assert!(!address.starts_with("http://127.0.0.1:28417/callback"), "Bitbucket would take {address}");
            assert_eq!(url::Url::parse(address).unwrap().as_str(), address, "a browser changes nothing in it");
        }
        addresses.sort();
        addresses.dedup();
        assert_eq!(addresses.len(), hosts.len());
    }
}
