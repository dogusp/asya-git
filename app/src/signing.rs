//! Signing in, as the window shows it: at which server, how far it is, and what is said. Only the browser is ever asked for a password or a token
//! (docs/DESIGN.md §5); what can be typed here names a server and the application its administrator registered there.

use asya_for_git_core::{Client, Server, callback_address};
use asya_for_git_model::{AccountId, Failure, FailureKind, Host, HostError, ServiceKind};
use secrecy::SecretString;

/// Where a sign-in stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) enum Step {
    /// The user chooses a service.
    #[default]
    Choose,
    /// The form for an own server.
    Form,
    /// The server is being asked.
    Starting,
    /// The code is shown, and is confirmed in the browser.
    Code,
    /// The browser is open.
    Waiting,
    /// Somebody is signed in.
    Done,
    /// It did not work.
    Failed,
}

impl Step {
    /// What QML calls it.
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Choose => "choose",
            Self::Form => "form",
            Self::Starting => "starting",
            Self::Code => "code",
            Self::Waiting => "waiting",
            Self::Done => "done",
            Self::Failed => "failed",
        }
    }
}

/// What is shown of it.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct View {
    pub(crate) step: Step,
    /// The kind of the own server whose form is open.
    pub(crate) form: Option<ServiceKind>,
    /// Where it is, `github.com`. A code is shown beside this and nowhere else.
    pub(crate) server: String,
    pub(crate) code: String,
    pub(crate) address: String,
    /// The browser was opened for it.
    pub(crate) is_open: bool,
    pub(crate) problem: String,
    pub(crate) account: String,
    /// There is no credential store: it lasts until the app closes.
    pub(crate) until_exit: bool,
}

impl View {
    /// The form for an own server of this kind.
    pub(crate) fn form(kind: ServiceKind) -> Self {
        Self { step: Step::Form, form: Some(kind), ..Self::default() }
    }

    /// The server is asked. What was typed in a form stays there for another try.
    pub(crate) fn starts(&mut self, server: &str) {
        *self = Self { step: Step::Starting, form: self.form, server: server.to_owned(), ..Self::default() };
    }

    /// The user has to do their part. `code` is the code and the server it belongs to.
    pub(crate) fn begins(&mut self, address: String, code: Option<(String, String)>) {
        self.address = address;
        self.step = if code.is_some() { Step::Code } else { Step::Waiting };
        if let Some((code, server)) = code {
            self.code = code;
            self.server = server;
        }
    }

    /// It is over: somebody signed in, or why not. One that the user stopped goes back to where it began.
    pub(crate) fn ends(&mut self, answer: Result<(String, bool), Failure>) {
        // Neither counts any more.
        self.code.clear();
        self.address.clear();
        match answer {
            Ok((account, until_exit)) => {
                self.step = Step::Done;
                self.account = account;
                self.until_exit = until_exit;
            }
            Err(failure) if failure.kind == FailureKind::Cancelled => self.goes_back(),
            Err(failure) => {
                // A form stays open, so that what is wrong in it can be changed.
                self.step = if self.form.is_some() { Step::Form } else { Step::Failed };
                self.problem = sentence(&failure);
            }
        }
    }

    /// To the form, or to the list of services.
    pub(crate) fn goes_back(&mut self) {
        *self = match (self.step, self.form) {
            (Step::Form, _) | (_, None) => Self::default(),
            (_, Some(kind)) => Self::form(kind),
        };
    }
}

/// What a failure says. The sentence of a sign-in is in the details, without a capital and a full stop.
pub(crate) fn sentence(failure: &Failure) -> String {
    let mut letters = failure.details.trim_end_matches('.').chars();
    match letters.next() {
        Some(first) => format!("{}{}.", first.to_uppercase(), letters.as_str()),
        None => failure.to_string(),
    }
}

/// The kind of service that QML names.
pub(crate) fn kind(name: &str) -> Option<ServiceKind> {
    [ServiceKind::GitHub, ServiceKind::GitLab, ServiceKind::Bitbucket, ServiceKind::BitbucketDataCenter]
        .into_iter()
        .find(|kind| key_of(*kind) == name)
}

/// What QML calls a kind of service.
pub(crate) const fn key_of(kind: ServiceKind) -> &'static str {
    match kind {
        ServiceKind::GitHub => "github",
        ServiceKind::GitLab => "gitlab",
        ServiceKind::Bitbucket => "bitbucket",
        ServiceKind::BitbucketDataCenter => "bitbucket-data-center",
    }
}

/// How an account is named across the bridge. Nobody but [`account`] takes it apart.
pub(crate) fn account_key(id: &AccountId) -> String {
    format!("{} {} {}", key_of(id.service), id.host.as_str(), id.user)
}

/// The account of this key among those who are signed in.
pub(crate) fn account<'a>(key: &str, mut ids: impl Iterator<Item = &'a AccountId>) -> Option<AccountId> {
    ids.find(|id| account_key(id) == key).cloned()
}

/// What is wrong in the form for an own server, each under its field.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Wrong {
    pub(crate) address: String,
    pub(crate) id: String,
    pub(crate) secret: String,
}

/// The server that somebody typed.
pub(crate) fn own_server(kind: ServiceKind, typed: &str) -> Result<Server, String> {
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Type the address of the server.".into());
    }
    let host = Host::parse(typed).map_err(|error| {
        match error {
            HostError::Unreadable => "This is not the address of a server.",
            HostError::NotHttps => "Only servers with https are used: on any other, everybody on the way could read your sign-in.",
            HostError::TooMuch => "Type only the address of the server, without a name, a password or a page.",
        }
        .to_owned()
    })?;
    Server::own(kind, host).map_err(|error| sentence(&Failure::with_details(FailureKind::Unknown, error.to_string())))
}

/// Server and application from the form.
pub(crate) fn own(kind: ServiceKind, address: &str, id: &str, secret: &SecretString) -> Result<(Server, Client), Wrong> {
    use secrecy::ExposeSecret;

    let server = own_server(kind, address);
    let client = Client::new(id.trim());
    let needs_secret = server.as_ref().is_ok_and(Server::needs_client_secret);
    let mut wrong = Wrong { address: server.as_ref().err().cloned().unwrap_or_default(), ..Wrong::default() };
    if client.is_err() {
        wrong.id = "Type the id of the application that is registered at the server.".into();
    }
    if needs_secret && secret.expose_secret().trim().is_empty() {
        wrong.secret = "This server also needs the secret of the application.".into();
    }
    let (Ok(server), Ok(client), true) = (server, client, wrong == Wrong::default()) else { return Err(wrong) };
    if !needs_secret {
        return Ok((server, client));
    }
    let client = client.with_secret(secret);
    client.map(|client| (server, client)).map_err(|_| Wrong { secret: "This can't be the secret of an application.".into(), ..wrong })
}

/// What the administrator registers at the server as the application's callback. Empty where none is needed, or while the address is not whole.
pub(crate) fn callback(kind: ServiceKind, typed: &str) -> String {
    match kind {
        // Its device flow has none.
        ServiceKind::GitHub => String::new(),
        _ => own_server(kind, typed).map(|server| callback_address(&server)).unwrap_or_default(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(text: &str) -> SecretString {
        SecretString::from(text.to_owned())
    }

    #[test]
    fn a_code_stands_beside_its_server_and_is_gone_at_the_end() {
        let mut view = View::default();
        view.starts("github.com");
        assert_eq!((view.step, view.server.as_str()), (Step::Starting, "github.com"));
        view.begins("https://github.com/login/device".into(), Some(("ABCD-1234".into(), "github.com".into())));
        assert_eq!((view.step, view.code.as_str(), view.server.as_str()), (Step::Code, "ABCD-1234", "github.com"));
        view.ends(Ok(("mara".into(), false)));
        assert_eq!((view.step, view.code.as_str(), view.address.as_str(), view.account.as_str()), (Step::Done, "", "", "mara"));
    }

    #[test]
    fn without_a_code_the_browser_is_waited_for() {
        let mut view = View::default();
        view.starts("gitlab.com");
        view.begins("https://gitlab.com/oauth/authorize".into(), None);
        assert_eq!((view.step, view.code.as_str()), (Step::Waiting, ""));
    }

    #[test]
    fn what_was_stopped_goes_back_and_what_failed_says_why() {
        let mut view = View::default();
        view.starts("gitlab.com");
        view.ends(Err(Failure::new(FailureKind::Cancelled)));
        assert_eq!(view, View::default());
        view.starts("gitlab.com");
        view.ends(Err(Failure::with_details(FailureKind::SignIn("gitlab.com".into()), "the sign-in took too long")));
        assert_eq!((view.step, view.problem.as_str()), (Step::Failed, "The sign-in took too long."));
        view.goes_back();
        assert_eq!(view, View::default());
    }

    #[test]
    fn a_form_stays_open_when_its_server_does_not_answer() {
        let mut view = View::form(ServiceKind::GitLab);
        view.starts("git.example");
        view.ends(Err(Failure::with_details(FailureKind::Offline, "the server did not answer")));
        assert_eq!((view.step, view.form), (Step::Form, Some(ServiceKind::GitLab)));
        view.starts("git.example");
        assert!(view.problem.is_empty());
        view.goes_back();
        assert_eq!(view, View::form(ServiceKind::GitLab));
        view.goes_back();
        assert_eq!(view, View::default());
    }

    #[test]
    fn a_form_says_what_is_wrong_under_each_field() {
        let wrong = own(ServiceKind::BitbucketDataCenter, "http://git.example", "", &secret("")).err().unwrap();
        assert!(wrong.address.contains("https") && !wrong.id.is_empty() && wrong.secret.is_empty());
        let wrong = own(ServiceKind::BitbucketDataCenter, "git.example", "an-id", &secret(" ")).err().unwrap();
        assert!(wrong.address.is_empty() && wrong.id.is_empty() && !wrong.secret.is_empty());
        assert!(own(ServiceKind::BitbucketDataCenter, "git.example", "an-id", &secret("a-secret")).is_ok());
        let (server, _) = own(ServiceKind::GitLab, " https://git.example/gitlab/ ", " an-id ", &secret("")).ok().unwrap();
        assert_eq!(server.host().as_str(), "git.example/gitlab");
        assert!(own_server(ServiceKind::GitHub, "  ").is_err());
    }

    #[test]
    fn the_callback_is_shown_where_one_is_needed() {
        assert_eq!(callback(ServiceKind::GitHub, "git.example"), "");
        assert_eq!(callback(ServiceKind::GitLab, "not a server"), "");
        assert!(callback(ServiceKind::GitLab, "git.example").starts_with("http://127.0.0.1:"));
    }

    #[test]
    fn an_account_is_found_by_its_key_alone() {
        let id = |user: &str| AccountId { service: ServiceKind::GitHub, host: Host::parse("git.example").unwrap(), user: user.into() };
        let all = [id("1"), id("12")];
        assert_eq!(account(&account_key(&all[1]), all.iter()), Some(id("12")));
        assert_eq!(account("github git.example 3", all.iter()), None);
        for kind in [ServiceKind::GitHub, ServiceKind::GitLab, ServiceKind::Bitbucket, ServiceKind::BitbucketDataCenter] {
            assert_eq!(super::kind(key_of(kind)), Some(kind));
        }
    }
}
