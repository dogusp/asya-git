//! Who am I: the least each service has to be asked to know the account behind a token.

use asya_for_git_model::{Account, AccountId, ServiceKind};
use serde::Deserialize;
use url::{Url, form_urlencoded};

use crate::{AuthError, Server, Token, Web, server::Addresses, web::Answer};

/// Asks the service whose token this is.
pub(crate) async fn who(web: &Web, server: &Server, token: &Token) -> Result<Account, AuthError> {
    let ask = Ask { web, server, token, addresses: web.addresses(server) };
    let known = match server.kind() {
        ServiceKind::GitHub => ask.github().await?,
        ServiceKind::GitLab => ask.gitlab().await?,
        ServiceKind::Bitbucket => ask.bitbucket().await?,
        ServiceKind::BitbucketDataCenter => ask.data_center().await?,
    };
    known.account(server)
}

/// What the answers come to.
struct Known {
    id: String,
    login: String,
    name: Option<String>,
    emails: Vec<String>,
    avatar: Option<String>,
}

impl Known {
    fn account(self, server: &Server) -> Result<Account, AuthError> {
        // The login is told to `git` line by line, and both are shown.
        let is_plain = |text: &str| !text.is_empty() && text.len() <= 256 && !text.chars().any(char::is_control);
        if !is_plain(&self.id) || !is_plain(&self.login) {
            return Err(AuthError::Unexpected("a user without a name"));
        }
        let name = self.name.filter(|name| is_plain(name.trim())).unwrap_or_else(|| self.login.clone());
        let mut emails: Vec<String> = Vec::new();
        for email in self.emails {
            if is_plain(&email) && email.contains('@') && !emails.contains(&email) {
                emails.push(email);
            }
        }
        Ok(Account {
            id: AccountId { service: server.kind(), host: server.host().clone(), user: self.id },
            login: self.login,
            name: name.trim().to_owned(),
            emails,
            avatar: self.avatar.filter(|address| is_own_picture(address, server)),
        })
    }
}

/// Whether a picture lies at the service itself. Others, such as Gravatar, would learn who uses the app.
fn is_own_picture(address: &str, server: &Server) -> bool {
    let Ok(url) = Url::parse(address) else { return false };
    let Some(host) = url.host_str().filter(|_| url.scheme() == "https") else { return false };
    let below = |parent: &str| host == parent || host.strip_suffix(parent).is_some_and(|rest| rest.ends_with('.'));
    let others: &[&str] = match server.kind() {
        ServiceKind::GitHub if server.is_public() => &["githubusercontent.com"],
        // Where Atlassian keeps the pictures of its accounts.
        ServiceKind::Bitbucket => &["atl-paas.net", "atlassian.com"],
        _ => &[],
    };
    below(server.host().name()) || others.iter().any(|other| below(other))
}

struct Ask<'a> {
    web: &'a Web,
    server: &'a Server,
    token: &'a Token,
    addresses: Addresses,
}

impl Ask<'_> {
    async fn get(&self, path: &str) -> Result<Answer, AuthError> {
        let answer = self.web.get(&self.addresses, &format!("{}{path}", self.addresses.api()), self.token).await?;
        if let Some(trouble) = answer.trouble() {
            return Err(trouble);
        }
        match answer.status {
            200..300 => Ok(answer),
            401 => Err(AuthError::SignInAgain),
            403 => Err(AuthError::Refused("forbidden".to_owned())),
            _ => Err(AuthError::Unexpected("this is not the API of this service")),
        }
    }

    /// Addresses are a help for commits, no part of the sign-in: whatever keeps them away, the sign-in goes on without them.
    async fn emails(&self, path: &str) -> Result<Option<Answer>, AuthError> {
        match self.get(path).await {
            Ok(answer) => Ok(Some(answer)),
            // A token that counts no longer is the one thing that matters here.
            Err(AuthError::SignInAgain) => Err(AuthError::SignInAgain),
            Err(error) => {
                tracing::debug!(%error, "the service told no addresses");
                Ok(None)
            }
        }
    }

    /// docs.github.com/en/rest/users/users and …/users/emails
    async fn github(&self) -> Result<Known, AuthError> {
        #[derive(Deserialize)]
        struct User {
            id: u64,
            login: String,
            name: Option<String>,
            email: Option<String>,
            avatar_url: Option<String>,
        }
        let user: User = self.get("/user").await?.json().ok_or(NO_USER)?;
        let list = self.emails("/user/emails?per_page=100").await?.and_then(|answer| answer.json::<Vec<GitHubEmail>>());
        let hidden = self.server.is_public().then(|| format!("{}+{}@users.noreply.github.com", user.id, user.login));
        let mut emails = github_emails(list.unwrap_or_default(), hidden.clone());
        emails.extend(user.email);
        if emails.is_empty() {
            // The list was kept from us, and the user shows none: a commit with GitHub's own is still theirs.
            emails.extend(hidden);
        }
        Ok(Known { id: user.id.to_string(), login: user.login, name: user.name, emails, avatar: user.avatar_url })
    }

    /// docs.gitlab.com/api/users, "Retrieve the current user"
    async fn gitlab(&self) -> Result<Known, AuthError> {
        #[derive(Deserialize)]
        struct User {
            id: u64,
            username: String,
            name: Option<String>,
            commit_email: Option<String>,
            email: Option<String>,
            public_email: Option<String>,
            avatar_url: Option<String>,
        }
        let user: User = self.get("/user").await?.json().ok_or(NO_USER)?;
        let emails = [user.commit_email, user.email, user.public_email].into_iter().flatten().collect();
        Ok(Known { id: user.id.to_string(), login: user.username, name: user.name, emails, avatar: user.avatar_url })
    }

    /// developer.atlassian.com/cloud/bitbucket/rest/api-group-users
    async fn bitbucket(&self) -> Result<Known, AuthError> {
        #[derive(Deserialize)]
        struct User {
            uuid: String,
            username: Option<String>,
            nickname: Option<String>,
            display_name: Option<String>,
            links: Option<Links>,
        }
        #[derive(Deserialize)]
        struct Links {
            avatar: Option<Link>,
        }
        #[derive(Deserialize)]
        struct Link {
            href: Option<String>,
        }
        #[derive(Deserialize)]
        struct Page {
            values: Vec<Email>,
        }
        #[derive(Deserialize)]
        struct Email {
            #[allow(clippy::struct_field_names, reason = "it is the name at the service")]
            email: String,
            #[serde(default)]
            is_primary: bool,
            #[serde(default)]
            is_confirmed: bool,
        }
        let user: User = self.get("/user").await?.json().ok_or(NO_USER)?;
        let page = self.emails("/user/emails?pagelen=100").await?.and_then(|answer| answer.json::<Page>());
        let mut list = page.map(|page| page.values).unwrap_or_default();
        list.retain(|email| email.is_confirmed);
        list.sort_by_key(|email| !email.is_primary);
        let login = user.username.or(user.nickname).or_else(|| user.display_name.clone()).unwrap_or_default();
        let avatar = user.links.and_then(|links| links.avatar).and_then(|link| link.href);
        Ok(Known { id: user.uuid, login, name: user.display_name, emails: list.into_iter().map(|email| email.email).collect(), avatar })
    }

    /// Data Center has no call for "who am I". Every answer to somebody signed in names them in `X-AUSERNAME`, and the list of users has the
    /// rest: developer.atlassian.com/server/bitbucket/rest, `GET /rest/api/latest/users`.
    async fn data_center(&self) -> Result<Known, AuthError> {
        #[derive(Deserialize)]
        struct Page {
            values: Vec<User>,
            #[serde(rename = "nextPageStart")]
            next: Option<u64>,
        }
        #[derive(Deserialize)]
        struct User {
            id: u64,
            name: String,
            #[serde(rename = "displayName")]
            display_name: Option<String>,
            #[serde(rename = "emailAddress")]
            email: Option<String>,
        }
        let first = self.get("/api/latest/users?limit=1").await?;
        let name = first.headers.get("x-ausername").and_then(|value| value.to_str().ok()).and_then(decoded);
        let name = name.ok_or(AuthError::Unexpected("Data Center does not say who is signed in"))?;
        let mut start = 0;
        // The filter finds the name in others' names and addresses too, so it may take some pages. Nobody has more than these.
        for _ in 0..20 {
            let query = form_urlencoded::Serializer::new(String::new())
                .append_pair("filter", &name)
                .append_pair("limit", "100")
                .append_pair("start", &start.to_string())
                .finish();
            let page: Page = self.get(&format!("/api/latest/users?{query}")).await?.json().ok_or(NO_USER)?;
            if let Some(user) = page.values.into_iter().find(|user| user.name.to_lowercase() == name.to_lowercase()) {
                let emails = user.email.into_iter().collect();
                return Ok(Known { id: user.id.to_string(), login: user.name, name: user.display_name, emails, avatar: None });
            }
            match page.next {
                Some(next) if next > start => start = next,
                _ => break,
            }
        }
        Err(NO_USER)
    }
}

const NO_USER: AuthError = AuthError::Unexpected("nothing about the user");

/// A header's value as Data Center writes it, encoded like a form.
fn decoded(value: &str) -> Option<String> {
    let whole = format!("name={value}");
    let mut pairs = form_urlencoded::parse(whole.as_bytes());
    let (_, name) = pairs.next()?;
    (pairs.next().is_none() && !name.is_empty() && !name.contains(char::REPLACEMENT_CHARACTER)).then(|| name.into_owned())
}

#[derive(Deserialize)]
struct GitHubEmail {
    email: String,
    #[serde(default)]
    primary: bool,
    #[serde(default)]
    verified: bool,
    visibility: Option<String>,
}

/// The best for commits first: the primary one, unless its owner hides it. Then it is GitHub's own `noreply` address, as GitHub refuses pushes
/// that show a hidden one if its owner wants that.
fn github_emails(mut list: Vec<GitHubEmail>, hidden: Option<String>) -> Vec<String> {
    list.retain(|email| email.verified);
    let is_hidden = list.iter().any(|email| email.primary && email.visibility.as_deref() == Some("private"));
    list.sort_by_key(|email| !email.primary);
    let mut emails: Vec<String> = list.into_iter().map(|email| email.email).collect();
    if is_hidden {
        let known = emails.iter().position(|email| email.contains("@users.noreply."));
        if let Some(first) = known.map(|at| emails.remove(at)).or(hidden) {
            emails.insert(0, first);
        }
    }
    emails
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::Host;

    use super::*;

    fn email(email: &str, primary: bool, verified: bool, visibility: Option<&str>) -> GitHubEmail {
        GitHubEmail { email: email.to_owned(), primary, verified, visibility: visibility.map(str::to_owned) }
    }

    #[test]
    fn the_best_address_for_commits_is_first() {
        let hidden = || Some("7+alex@users.noreply.github.com".to_owned());
        let list = || vec![email("other@site.example", false, true, None), email("alex@site.example", true, true, Some("public"))];
        assert_eq!(github_emails(list(), hidden()), ["alex@site.example", "other@site.example"]);
        let mut private = list();
        private[1].visibility = Some("private".to_owned());
        assert_eq!(github_emails(private, hidden()), ["7+alex@users.noreply.github.com", "alex@site.example", "other@site.example"]);
        let own = vec![
            email("alex@site.example", true, true, Some("private")),
            email("alex@users.noreply.github.com", false, true, None),
            email("new@site.example", false, false, None),
        ];
        assert_eq!(github_emails(own, hidden()), ["alex@users.noreply.github.com", "alex@site.example"]);
        assert!(github_emails(Vec::new(), hidden()).is_empty());
    }

    #[test]
    fn pictures_come_from_the_service_only() {
        let public = |kind| Server::public(kind).unwrap();
        let own = Server::own(ServiceKind::GitLab, Host::parse("git.example:8443/gitlab").unwrap()).unwrap();
        for (server, address, good) in [
            (public(ServiceKind::GitHub), "https://avatars.githubusercontent.com/u/7?v=4", true),
            (public(ServiceKind::GitHub), "http://avatars.githubusercontent.com/u/7", false),
            (public(ServiceKind::GitHub), "https://evilgithubusercontent.com/u/7", false),
            (public(ServiceKind::GitLab), "https://gitlab.com/uploads/-/system/user/avatar/7/a.png", true),
            (public(ServiceKind::GitLab), "https://secure.gravatar.com/avatar/00", false),
            (public(ServiceKind::Bitbucket), "https://bitbucket.org/account/alex/avatar/", true),
            (public(ServiceKind::Bitbucket), "https://avatar-management--avatars.us-west-2.prod.public.atl-paas.net/7", true),
            (own.clone(), "https://git.example:8443/gitlab/uploads/7.png", true),
            (own, "javascript:alert(1)", false),
        ] {
            assert_eq!(is_own_picture(address, &server), good, "{address}");
        }
    }

    #[test]
    fn a_name_in_a_header_is_decoded() {
        assert_eq!(decoded("jcitizen").as_deref(), Some("jcitizen"));
        assert_eq!(decoded("jane%40site.example").as_deref(), Some("jane@site.example"));
        assert_eq!(decoded("jane+citizen").as_deref(), Some("jane citizen"));
        for value in ["", "%FF", "a&b=c"] {
            assert_eq!(decoded(value), None, "{value:?}");
        }
    }

    #[test]
    fn a_name_that_adds_a_line_is_no_name() {
        let known =
            |login: &str| Known { id: "7".to_owned(), login: login.to_owned(), name: Some(" ".to_owned()), emails: vec![], avatar: None };
        let server = Server::public(ServiceKind::GitHub).unwrap();
        assert!(known("alex\nhost=evil.example").account(&server).is_err());
        assert!(known("").account(&server).is_err());
        assert_eq!(known("alex").account(&server).unwrap().name, "alex");
    }
}
