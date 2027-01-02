//! Whether there is a newer version: the one thing the app reaches that is not the user's own (docs/ARCHITECTURE.md §10). GitHub is asked for the last
//! release of this project, without any sign-in, and hears nothing but the name of the app. Nothing is downloaded.

use std::time::Duration;

use asya_for_git_model::{Failure, FailureKind};
use reqwest::{Client, ClientBuilder, StatusCode, redirect::Policy};

use crate::Core;

/// Where it is asked.
const LATEST: &str = "https://api.github.com/repos/dogusp/asya-git/releases/latest";
/// The page for the browser. It is never taken from the answer.
const PAGE: &str = "https://github.com/dogusp/asya-git/releases/tag/";
/// An answer with its notes has some kilobytes.
const LARGEST: usize = 1024 * 1024;

type Number = (u32, u32, u32);

/// A version that is newer than this one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewVersion {
    /// "1.2.0".
    pub name: String,
    /// The page to open.
    pub page: String,
}

/// The way to the page of releases.
#[derive(Debug, Clone)]
pub struct Versions {
    client: Client,
    address: String,
}

fn settings() -> ClientBuilder {
    Client::builder()
        // GitHub refuses requests without a name.
        .user_agent("asya-for-git")
        .redirect(Policy::none())
        .referer(false)
        .connect_timeout(Duration::from_secs(15))
        .timeout(Duration::from_secs(30))
}

/// Only what we give our releases: `v1.2.3`. Everything else is not offered.
fn number(tag: &str) -> Option<Number> {
    let mut parts = tag.strip_prefix('v').unwrap_or(tag).split('.').map(|part| {
        let is_plain = !part.is_empty() && part.bytes().all(|letter| letter.is_ascii_digit());
        if is_plain { part.parse().ok() } else { None }
    });
    let number = (parts.next()??, parts.next()??, parts.next()??);
    parts.next().is_none().then_some(number)
}

fn unreadable() -> Failure {
    Failure::with_details(FailureKind::Unknown, "GitHub's answer about the newest version can't be read.")
}

impl Versions {
    /// The real one. Nothing is reached yet.
    ///
    /// # Errors
    /// If the system lets no secure connection be made.
    pub fn new() -> Result<Self, Failure> {
        let client = settings().https_only(true).build();
        let client = client.map_err(|error| Failure::with_details(FailureKind::Unknown, error.to_string()))?;
        Ok(Self { client, address: LATEST.to_owned() })
    }

    async fn newer_than(&self, this: Number) -> Result<Option<NewVersion>, Failure> {
        let offline = |_| Failure::new(FailureKind::Offline);
        let mut response = self.client.get(&self.address).header("accept", "application/vnd.github+json").send().await.map_err(offline)?;
        match response.status() {
            StatusCode::OK => {}
            // There is no release yet.
            StatusCode::NOT_FOUND => return Ok(None),
            status => {
                let text = format!("GitHub did not tell the newest version ({}).", status.as_u16());
                return Err(Failure::with_details(FailureKind::Unknown, text));
            }
        }
        let mut body = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(offline)? {
            if body.len() + chunk.len() > LARGEST {
                return Err(unreadable());
            }
            body.extend_from_slice(&chunk);
        }
        let answer: serde_json::Value = serde_json::from_slice(&body).map_err(|_| unreadable())?;
        let tag = answer.get("tag_name").and_then(serde_json::Value::as_str).ok_or_else(unreadable)?;
        Ok(number(tag).filter(|newest| *newest > this).map(|(major, minor, patch)| {
            let name = format!("{major}.{minor}.{patch}");
            NewVersion { page: format!("{PAGE}v{name}"), name }
        }))
    }
}

impl Core {
    /// Looks for a newer version. `by_hand` is the user's own "Look now"; otherwise nobody is asked while the setting is off.
    ///
    /// # Errors
    /// `Offline`, or what GitHub answered. When the user did not ask for it, that is nothing to tell.
    pub async fn new_version(&self, by_hand: bool) -> Result<Option<NewVersion>, Failure> {
        if !by_hand && !self.0.parts.store.settings().advanced.look_for_new_version {
            return Ok(None);
        }
        // A test sees to it that this can be read.
        let this = number(env!("CARGO_PKG_VERSION")).unwrap_or_default();
        self.0.parts.versions.newer_than(this).await
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;
    use wiremock::{Mock, MockServer, ResponseTemplate, matchers::method};

    use super::*;

    async fn asked(answer: ResponseTemplate) -> (Result<Option<NewVersion>, Failure>, Vec<wiremock::Request>) {
        let mock = MockServer::start().await;
        Mock::given(method("GET")).respond_with(answer).mount(&mock).await;
        let versions = Versions { client: settings().no_proxy().build().unwrap(), address: mock.uri() };
        (versions.newer_than((1, 9, 0)).await, mock.received_requests().await.unwrap())
    }

    #[test]
    fn numbers_are_compared_as_numbers() {
        assert!(number("v1.10.0") > number("1.9.9"));
        for strange in ["", "v1", "1.2", "1.2.3.4", "1.2.3-beta", "1.+2.3", "1..3", "99999999999.0.0", "v1.2.3/../evil"] {
            assert_eq!(number(strange), None, "{strange}");
        }
    }

    #[test]
    fn this_version_has_such_a_number() {
        assert!(number(env!("CARGO_PKG_VERSION")).is_some());
    }

    #[tokio::test]
    async fn a_newer_one_is_told_with_our_own_page() {
        let answer = json!({ "tag_name": "v1.10.0", "html_url": "https://evil.example" });
        let (answer, requests) = asked(ResponseTemplate::new(200).set_body_json(answer)).await;
        let page = "https://github.com/dogusp/asya-git/releases/tag/v1.10.0".to_owned();
        assert_eq!(answer, Ok(Some(NewVersion { name: "1.10.0".into(), page })));
        assert_eq!(requests.len(), 1);
        assert!(!requests[0].headers.contains_key("authorization"));
        assert_eq!(requests[0].headers["user-agent"], "asya-for-git");
    }

    #[tokio::test(flavor = "multi_thread")]
    async fn switched_off_nobody_is_asked_but_by_the_users_own_hand() {
        let mock = MockServer::start().await;
        let answer = ResponseTemplate::new(200).set_body_json(json!({ "tag_name": "v9999.0.0" }));
        Mock::given(method("GET")).respond_with(answer).mount(&mock).await;
        let versions = Versions { client: settings().no_proxy().build().unwrap(), address: mock.uri() };
        let setting = crate::common::Setting { service: "http://127.0.0.1:9", has_trash: true, helper: None, of_the_user: Vec::new() };
        let yard = crate::common::yard_at(&setting, versions);
        let asked = async || mock.received_requests().await.unwrap().len();
        let name = |found: Result<Option<NewVersion>, Failure>| found.unwrap().map(|version| version.name);

        yard.store.change_settings(|settings| settings.advanced.look_for_new_version = false);
        assert_eq!(yard.core.new_version(false).await, Ok(None));
        assert_eq!(asked().await, 0, "nothing was sent");
        assert_eq!(name(yard.core.new_version(true).await).as_deref(), Some("9999.0.0"));
        assert_eq!(asked().await, 1);
        yard.store.change_settings(|settings| settings.advanced.look_for_new_version = true);
        assert_eq!(name(yard.core.new_version(false).await).as_deref(), Some("9999.0.0"));
        assert_eq!(asked().await, 2);
    }

    #[tokio::test]
    async fn nothing_newer_is_no_news_and_no_answer_is_not_nothing_newer() {
        for tag in ["v1.9.0", "v1.8.7", "nightly"] {
            assert_eq!(asked(ResponseTemplate::new(200).set_body_json(json!({ "tag_name": tag }))).await.0, Ok(None), "{tag}");
        }
        assert_eq!(asked(ResponseTemplate::new(404)).await.0, Ok(None));
        for answer in [ResponseTemplate::new(403), ResponseTemplate::new(302), ResponseTemplate::new(200).set_body_string("<html>")] {
            assert!(asked(answer).await.0.is_err());
        }
    }
}
