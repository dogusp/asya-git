//! A server and the addresses of its sign-in and API.

use asya_for_git_model::{AccountId, Host, ServiceKind};
use url::Url;

use crate::AuthError;

/// A service at a server.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Server {
    kind: ServiceKind,
    host: Host,
}

impl Server {
    /// The public one of a service. None if everybody runs their own.
    #[must_use]
    pub fn public(kind: ServiceKind) -> Option<Self> {
        let host = Host::parse(kind.public_host()?).ok()?;
        Some(Self { kind, host })
    }

    /// Somebody's own. The address of the public one gives the public one.
    ///
    /// # Errors
    /// If the service has no servers of one's own.
    pub fn own(kind: ServiceKind, host: Host) -> Result<Self, AuthError> {
        let server = Self { kind, host };
        if kind == ServiceKind::Bitbucket && !server.is_public() {
            return Err(AuthError::NoOwnServers(kind.name()));
        }
        Ok(server)
    }

    pub(crate) fn of(account: &AccountId) -> Self {
        Self { kind: account.service, host: account.host.clone() }
    }

    /// The kind of service.
    #[must_use]
    pub fn kind(&self) -> ServiceKind {
        self.kind
    }

    /// Where it is.
    #[must_use]
    pub fn host(&self) -> &Host {
        &self.host
    }

    /// Whether it is the public one.
    #[must_use]
    pub fn is_public(&self) -> bool {
        self.kind.public_host() == Some(self.host.as_str())
    }

    /// Whether its registration has a secret that every token request shows. Then an own server's administrator has to give it with the id.
    #[must_use]
    pub fn needs_client_secret(&self) -> bool {
        match self.kind {
            ServiceKind::GitHub | ServiceKind::GitLab => false,
            ServiceKind::Bitbucket | ServiceKind::BitbucketDataCenter => true,
        }
    }

    pub(crate) fn addresses(&self) -> Addresses {
        let web = self.host.url();
        let api = match self.kind {
            ServiceKind::GitHub if self.is_public() => "https://api.github.com".to_owned(),
            // GitHub Enterprise Cloud with data residency has its API beside it, Enterprise Server below it.
            ServiceKind::GitHub if self.host.name().ends_with(".ghe.com") => format!("https://api.{}", self.host),
            ServiceKind::Bitbucket => "https://api.bitbucket.org".to_owned(),
            _ => web.clone(),
        };
        Addresses { kind: self.kind, beside: api != web, web, api }
    }
}

/// Where a server answers. No address here ends in a slash.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Addresses {
    kind: ServiceKind,
    /// The API has a host of its own.
    beside: bool,
    web: String,
    api: String,
}

impl Addresses {
    /// The same with a stand-in in the place of both hosts.
    pub(crate) fn at(self, stand_in: &str) -> Self {
        let web = stand_in.trim_end_matches('/').to_owned();
        let api = if self.beside { format!("{web}/api-host") } else { web.clone() };
        Self { web, api, ..self }
    }

    /// The server itself.
    pub(crate) fn web(&self) -> &str {
        &self.web
    }

    /// Where the browser goes for a code. GitHub has the device flow instead.
    pub(crate) fn authorize(&self) -> String {
        let path = match self.kind {
            ServiceKind::GitHub => "/login/oauth/authorize",
            ServiceKind::GitLab => "/oauth/authorize",
            ServiceKind::Bitbucket => "/site/oauth2/authorize",
            ServiceKind::BitbucketDataCenter => "/rest/oauth2/latest/authorize",
        };
        format!("{}{path}", self.web)
    }

    /// Where a code or an old token becomes a new one.
    pub(crate) fn token(&self) -> String {
        let path = match self.kind {
            ServiceKind::GitHub => "/login/oauth/access_token",
            ServiceKind::GitLab => "/oauth/token",
            ServiceKind::Bitbucket => "/site/oauth2/access_token",
            ServiceKind::BitbucketDataCenter => "/rest/oauth2/latest/token",
        };
        format!("{}{path}", self.web)
    }

    /// Where the device flow of GitHub begins.
    pub(crate) fn device_code(&self) -> String {
        format!("{}/login/device/code", self.web)
    }

    /// The API, with its version.
    pub(crate) fn api(&self) -> String {
        let path = match self.kind {
            ServiceKind::GitHub if self.beside => "",
            ServiceKind::GitHub => "/api/v3",
            ServiceKind::GitLab => "/api/v4",
            ServiceKind::Bitbucket => "/2.0",
            // Data Center has several, side by side: `/api/latest`, `/build-status/latest`…
            ServiceKind::BitbucketDataCenter => "/rest",
        };
        format!("{}{path}", self.api)
    }

    /// Whether a token may go to this address: the API's scheme, host, port and folder, and nothing else.
    pub(crate) fn is_api(&self, url: &Url) -> bool {
        // GraphQL stands beside the versions: `/api/graphql`.
        let below = match self.kind {
            _ if self.beside => "/",
            ServiceKind::BitbucketDataCenter => "/rest/",
            _ => "/api/",
        };
        let Ok(own) = Url::parse(&format!("{}{below}", self.api)) else { return false };
        url.username().is_empty() && url.password().is_none() && url.origin() == own.origin() && url.path().starts_with(own.path())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn own(kind: ServiceKind, host: &str) -> Addresses {
        Server::own(kind, Host::parse(host).unwrap()).unwrap().addresses()
    }

    #[test]
    fn addresses_are_those_of_the_documentation() {
        let github = Server::public(ServiceKind::GitHub).unwrap().addresses();
        assert_eq!(github.device_code(), "https://github.com/login/device/code");
        assert_eq!(github.token(), "https://github.com/login/oauth/access_token");
        assert_eq!(github.api(), "https://api.github.com");
        assert_eq!(own(ServiceKind::GitHub, "git.example").api(), "https://git.example/api/v3");
        assert_eq!(own(ServiceKind::GitHub, "octocorp.ghe.com").api(), "https://api.octocorp.ghe.com");
        let gitlab = own(ServiceKind::GitLab, "git.example:8443/gitlab");
        assert_eq!(gitlab.authorize(), "https://git.example:8443/gitlab/oauth/authorize");
        assert_eq!(gitlab.token(), "https://git.example:8443/gitlab/oauth/token");
        assert_eq!(gitlab.api(), "https://git.example:8443/gitlab/api/v4");
        let bitbucket = Server::public(ServiceKind::Bitbucket).unwrap().addresses();
        assert_eq!(bitbucket.authorize(), "https://bitbucket.org/site/oauth2/authorize");
        assert_eq!(bitbucket.token(), "https://bitbucket.org/site/oauth2/access_token");
        assert_eq!(bitbucket.api(), "https://api.bitbucket.org/2.0");
        let center = own(ServiceKind::BitbucketDataCenter, "git.example/bitbucket");
        assert_eq!(center.authorize(), "https://git.example/bitbucket/rest/oauth2/latest/authorize");
        assert_eq!(center.token(), "https://git.example/bitbucket/rest/oauth2/latest/token");
        assert_eq!(center.api(), "https://git.example/bitbucket/rest");
    }

    #[test]
    fn public_servers_are_known_however_they_are_given() {
        assert!(Server::public(ServiceKind::BitbucketDataCenter).is_none());
        assert!(Server::own(ServiceKind::GitHub, Host::parse("https://GitHub.com/").unwrap()).unwrap().is_public());
        assert!(!Server::own(ServiceKind::GitHub, Host::parse("github.com:8443").unwrap()).unwrap().is_public());
        assert_eq!(
            Server::own(ServiceKind::Bitbucket, Host::parse("git.example").unwrap()).unwrap_err(),
            AuthError::NoOwnServers("Bitbucket")
        );
    }

    #[test]
    fn a_token_goes_to_its_own_api_only() {
        let cases = [
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "https://api.github.com/user", true),
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "https://api.github.com/graphql", true),
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "http://api.github.com/user", false),
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "https://api.github.com:8443/user", false),
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "https://api.github.com.evil.example/user", false),
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "https://x@api.github.com/user", false),
            (Server::public(ServiceKind::GitHub).unwrap().addresses(), "https://github.com/user", false),
            (own(ServiceKind::GitHub, "git.example"), "https://git.example/api/v3/user", true),
            (own(ServiceKind::GitHub, "git.example"), "https://git.example/api/graphql", true),
            (own(ServiceKind::GitHub, "git.example"), "https://git.example/somebody/page", false),
            (own(ServiceKind::GitLab, "git.example/gitlab"), "https://git.example/gitlab/api/v4/user", true),
            (own(ServiceKind::GitLab, "git.example/gitlab"), "https://git.example/other/api/v4/user", false),
            (own(ServiceKind::GitLab, "git.example/gitlab"), "https://git.example/gitlab/api/../../other", false),
            (own(ServiceKind::GitLab, "git.example/gitlab"), "https://git.example/gitlab/api/%2e%2e/%2e%2e/other", false),
            (own(ServiceKind::BitbucketDataCenter, "git.example"), "https://git.example/rest/api/latest/users", true),
            (own(ServiceKind::BitbucketDataCenter, "git.example"), "https://git.example/restless", false),
        ];
        for (addresses, url, allowed) in cases {
            assert_eq!(addresses.is_api(&Url::parse(url).unwrap()), allowed, "{url}");
        }
    }
}
