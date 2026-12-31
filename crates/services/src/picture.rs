//! Pictures of people, from the services' own servers only: Gravatar and others would learn who uses the app.

use asya_for_git_model::{Account, Failure, FailureKind, ServiceKind};
use reqwest::{Method, header::LOCATION};
use url::Url;

use crate::network::Network;

/// The most of a picture that is read. They are asked for in small sizes.
const LARGEST: usize = 1024 * 1024;
/// How often a picture may be somewhere else.
const MOVES: usize = 3;

/// A picture as it came. Whoever shows it decodes it with limits.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    /// The media type the server gave, such as `image/png`. Never SVG.
    pub kind: String,
    /// The bytes.
    pub bytes: Vec<u8>,
}

/// Whether a picture lies at the service itself.
pub(crate) fn is_own(account: &Account, url: &Url) -> bool {
    let Some(host) = url.host_str().filter(|_| url.scheme() == "https" && url.username().is_empty() && url.password().is_none()) else {
        return false;
    };
    let below = |parent: &str| host == parent || host.strip_suffix(parent).is_some_and(|rest| rest.ends_with('.'));
    let server = account.id.host.name();
    let others: &[&str] = match account.id.service {
        ServiceKind::GitHub if server == "github.com" => &["githubusercontent.com"],
        // Where Atlassian keeps the pictures of its accounts.
        ServiceKind::Bitbucket => &["atl-paas.net", "atlassian.com"],
        _ => &[],
    };
    below(server) || others.iter().any(|other| below(other))
}

/// The address, if a picture may be fetched there.
pub(crate) fn address(account: &Account, given: Option<&str>) -> Option<String> {
    let url = Url::parse(given?).ok()?;
    is_own(account, &url).then(|| url.into())
}

/// Fetches a picture. No sign-in goes with it, so following it to another of the service's own servers gives nothing away.
pub(crate) async fn fetch(network: &Network, account: &Account, address: &str) -> Result<Picture, Failure> {
    let refused = || Failure::with_details(FailureKind::Unknown, "The picture is not at one of the service's own servers.");
    let mut url = Url::parse(address).map_err(|_| refused())?;
    for _ in 0..=MOVES {
        if !is_own(account, &url) {
            return Err(refused());
        }
        let name = url.host_str().unwrap_or_default().to_owned();
        let real = network.picture_url(&url).map_err(|trouble| trouble.failure(&name))?;
        let request = network.request(Method::GET, &real).map_err(|trouble| trouble.failure(&name))?.header("accept", "image/*");
        let host = network.host(&real);
        let _turn = host.turn().await;
        let answer = network.send(request, LARGEST).await.map_err(|trouble| trouble.failure(&name))?;
        match answer.status {
            200 => {
                let kind = answer.kind();
                // SVG is a document with links and scripts in it.
                if !kind.starts_with("image/") || kind.starts_with("image/svg") {
                    return Err(Failure::with_details(FailureKind::Unknown, "What lies there is no picture."));
                }
                return Ok(Picture { kind, bytes: answer.body.to_vec() });
            }
            301 | 302 | 303 | 307 | 308 => {
                let next = answer.headers.get(LOCATION).and_then(|value| value.to_str().ok()).ok_or_else(refused)?;
                url = url.join(next).map_err(|_| refused())?;
            }
            404 | 410 => return Err(Failure::new(FailureKind::NotFound)),
            429 => return Err(Failure::new(FailureKind::Wait(60))),
            500.. => return Err(Failure::new(FailureKind::ServiceTrouble(answer.status))),
            _ => return Err(Failure::new(FailureKind::NoPermission)),
        }
    }
    Err(refused())
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::{AccountId, Host};

    use super::*;

    fn account(service: ServiceKind, host: &str) -> Account {
        let id = AccountId { service, host: Host::parse(host).unwrap(), user: "7".into() };
        Account { id, login: "alexmoreau".into(), name: "Alex Moreau".into(), emails: Vec::new(), avatar: None }
    }

    #[test]
    fn pictures_of_others_are_not_fetched() {
        let is = |service, host: &str, url: &str| address(&account(service, host), Some(url)).is_some();
        assert!(is(ServiceKind::GitHub, "github.com", "https://avatars.githubusercontent.com/u/7?v=4"));
        assert!(is(ServiceKind::GitLab, "gitlab.com", "https://gitlab.com/uploads/-/system/user/avatar/7/avatar.png"));
        assert!(is(ServiceKind::Bitbucket, "bitbucket.org", "https://avatar-management--avatars.us-west-2.prod.public.atl-paas.net/x/128"));
        assert!(is(ServiceKind::GitHub, "git.example", "https://avatars.git.example/u/7"));
        for (service, host, url) in [
            (ServiceKind::GitLab, "gitlab.com", "https://secure.gravatar.com/avatar/00"),
            (ServiceKind::GitHub, "git.example", "https://avatars.githubusercontent.com/u/7"),
            (ServiceKind::GitHub, "github.com", "https://evilgithubusercontent.com/u/7"),
            (ServiceKind::GitHub, "github.com", "http://avatars.githubusercontent.com/u/7"),
            (ServiceKind::GitHub, "github.com", "https://x@avatars.githubusercontent.com/u/7"),
            (ServiceKind::GitHub, "github.com", "data:image/png;base64,AA"),
            (ServiceKind::GitHub, "github.com", ""),
        ] {
            assert!(!is(service, host, url), "{url}");
        }
        assert_eq!(address(&account(ServiceKind::GitHub, "github.com"), None), None);
    }
}
