//! What `ssh` and `git` ask while they run, as the window asks it: a server that is not known yet, the passphrase of a key and the like
//! (docs/DESIGN.md §5). The operation waits until [`answer`]ed, so every question comes to a dialog or is declined at once.
//!
//! One is shown at a time, over whatever is open. What is typed goes from the field to the core and is kept nowhere here.

use std::{
    collections::VecDeque,
    sync::{Arc, Mutex, PoisonError},
};

use asya_for_git_core::{About, Reply, UnknownHost};
use asya_for_git_model::{Failure, FailureKind, Host, RepositoryId};
use secrecy::SecretString;

use crate::{
    desk::{self, News},
    listed,
    notices::{self, Act, Banner, Kind},
    open, shown,
};

/// `ssh` reads this much of an answer, in bytes (`ANSWER_MAX` in crates/helper/src/desk.rs). A longer one would be taken for a no.
const LONGEST: usize = 1023;

/// The dialogs of the window, by their names in `Main.qml`.
const HOST: &str = "asked-host";
const SECRET: &str = "asked-secret";
const TEXT: &str = "asked-text";

/// Beside every question that a server can have a hand in.
const NO_TOKEN: &str = "GitHub, GitLab and Bitbucket never ask for a password or a token over SSH. Do not type one of theirs here.";

/// For a server that is asked about and that no remote of the run names.
const NOT_A_REMOTE: &str =
    "No remote names this server. It can be one from your SSH configuration, a step on the way to another, or that of a submodule.";

/// So much of a user's name is shown, in letters. It stands in the address of a remote, which a stranger can have written.
const USER_SHOWN: usize = 64;

/// What a dialog says. Texts from outside are in `subject`, `user`, `quote`, `fingerprint`, `key_kind`, `details` and `field` alone; the core made their
/// hidden characters visible.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Words {
    /// Which dialog.
    pub(crate) dialog: &'static str,
    pub(crate) title: &'static str,
    pub(crate) text: &'static str,
    /// What it is about: a server, a key.
    pub(crate) subject: String,
    /// The user's name at that server.
    pub(crate) user: String,
    /// The question in the words of whoever asks.
    pub(crate) quote: String,
    pub(crate) key_kind: String,
    pub(crate) fingerprint: String,
    /// What speaks for care.
    pub(crate) warning: String,
    /// What else is good to know.
    pub(crate) hint: String,
    /// What SSH says beside it.
    pub(crate) details: String,
    /// The label of the field.
    pub(crate) field: &'static str,
    /// What was wrong with the last answer.
    pub(crate) problem: &'static str,
    pub(crate) can_remember: bool,
    /// An empty answer is none.
    pub(crate) needs_text: bool,
    /// The keyboard starts in the field, as what is typed stays on this computer. Where it can go to a server, it starts on the way out.
    pub(crate) starts_in_field: bool,
    /// The button that answers. Empty if there is nothing to answer.
    pub(crate) yes: &'static str,
    pub(crate) leave: &'static str,
}

/// What QML draws.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct Shown {
    /// The core's number of it. None if nothing is asked.
    pub(crate) number: Option<u64>,
    /// The repository it is for, if that is not open.
    pub(crate) elsewhere: String,
    pub(crate) words: Words,
}

struct Waiting {
    number: u64,
    repository: Option<RepositoryId>,
    words: Words,
}

/// The first is shown.
struct Queue(VecDeque<Waiting>);

static QUEUE: Mutex<Queue> = Mutex::new(Queue(VecDeque::new()));

/// Changes what waits, and has the window open the dialog of the one that came to the front. One whose turn is over closes itself.
fn change<R>(change: impl FnOnce(&mut Queue) -> R) -> R {
    let (result, next) = {
        let mut queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        let before = queue.first();
        let result = change(&mut queue);
        (result, queue.first().filter(|next| Some(*next) != before))
    };
    desk::news().tell(&News::Ssh);
    if let Some((number, dialog)) = next {
        open::want(dialog, number.to_string());
    }
    result
}

/// The core asks. It waits on the thread that says so, so nothing here waits for the core.
pub(crate) fn ask(number: u64, repository: Option<RepositoryId>, about: &About) {
    if let Some(words) = words(about) {
        change(|queue| queue.add(Waiting { number, repository, words }));
    } else {
        tracing::error!("the core asked the user for a sign-in, which is its own to give");
        reply(number, Reply::No);
    }
}

/// Nobody waits for the answer any more.
pub(crate) fn no_more(number: u64) {
    change(|queue| queue.take(number));
}

/// The dialog of this question is closed. One that is not asked any more is passed over.
pub(crate) fn answer(number: u64, with: Reply) {
    if change(|queue| queue.take(number)) {
        reply(number, with);
    }
}

fn reply(number: u64, with: Reply) {
    desk::spawn(async move {
        if let Some(core) = open::core() {
            core.answer(number, with).await;
        }
    });
}

/// Answers with what was typed. False, and the question stays, if `ssh` could not take it.
pub(crate) fn answer_text(number: u64, text: SecretString, remember: bool) -> bool {
    let fits = fits(&text);
    if fits {
        answer(number, Reply::Text { text, remember });
    }
    fits
}

fn fits(text: &SecretString) -> bool {
    use secrecy::ExposeSecret;

    let text = text.expose_secret();
    text.len() <= LONGEST && !text.contains(['\n', '\r', '\0'])
}

pub(crate) fn shown() -> Shown {
    let (number, repository, words) = {
        let queue = QUEUE.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(Waiting { number, repository, words }) = queue.0.front() else { return Shown::default() };
        (*number, *repository, words.clone())
    };
    let elsewhere = match repository {
        // Only a clone belongs to none yet.
        None => "This is for the repository that is being cloned.".to_owned(),
        Some(id) if open::is_open(id) => String::new(),
        Some(id) => elsewhere(&listed::name(id)),
    };
    Shown { number: Some(number), elsewhere, words }
}

/// `name` is empty for one that is not in the list any more.
fn elsewhere(name: &str) -> String {
    match name {
        "" => "This is for a repository that is not open now.".to_owned(),
        name => format!("This is for {}, not for what is open now.", shown::line(name)),
    }
}

impl Queue {
    fn first(&self) -> Option<(u64, &'static str)> {
        self.0.front().map(|waiting| (waiting.number, waiting.words.dialog))
    }

    fn add(&mut self, waiting: Waiting) {
        self.0.push_back(waiting);
    }

    /// Whether it was there.
    fn take(&mut self, number: u64) -> bool {
        let before = self.0.len();
        self.0.retain(|waiting| waiting.number != number);
        self.0.len() != before
    }
}

/// A notification for a question that comes while nobody works in the window: its title and its text. It can be read on a locked screen, so it names no
/// key, user or server.
pub(crate) fn notice(about: &About) -> Option<(&'static str, &'static str)> {
    words(about).map(|words| (words.title, "Git waits for your answer."))
}

/// None for what is never asked of the user.
fn words(about: &About) -> Option<Words> {
    let of_secret = Words { dialog: SECRET, needs_text: true, leave: "Cancel", ..Words::default() };
    Some(match about {
        // The core gives it by itself. There is no field for it.
        About::SignIn { .. } => return None,
        About::UnknownHost(host) => of_host(host),
        About::Passphrase { key, name, again } => Words {
            title: "Unlock your SSH key",
            text: if name.is_empty() {
                "SSH needs the passphrase of a key and does not say of which."
            } else {
                "SSH needs the passphrase of this key:"
            },
            subject: name.clone(),
            field: "Passphrase",
            problem: if *again { "That was not the passphrase of this key." } else { "" },
            can_remember: key.as_ref().is_some_and(|key| key.fingerprint.is_some()),
            starts_in_field: true,
            yes: "Unlock",
            ..of_secret
        },
        About::Password { user, host, is_of_a_remote, again } => Words {
            title: "Send your password to this server?",
            text: "This server asks for the password of your own user there:",
            subject: host.clone(),
            user: cut(user),
            warning: NO_TOKEN.to_owned(),
            hint: of_name(host, *is_of_a_remote),
            field: "Password",
            problem: if *again { "The server did not take that password." } else { "" },
            yes: "Send",
            ..of_secret
        },
        About::Pin { kind, name } => Words {
            title: "Unlock your security key",
            text: "SSH needs the PIN of this key:",
            subject: name.clone().unwrap_or_else(|| kind.clone()),
            field: "PIN",
            starts_in_field: true,
            yes: "Unlock",
            ..of_secret
        },
        About::Other { text, warning } => Words {
            title: "Send an answer?",
            text: "SSH passes this question on. Its words are those of the server, or of a program on this computer:",
            quote: text.clone(),
            warning: warning.iter().copied().chain([NO_TOKEN]).collect::<Vec<_>>().join("\n"),
            field: "Answer",
            // "Press Enter to go on."
            needs_text: false,
            yes: "Send",
            ..of_secret
        },
        About::Touch { kind, fingerprint } => Words {
            dialog: TEXT,
            title: "Touch your security key",
            text: "SSH waits for it. This closes by itself when it is done.",
            subject: format!("{kind} {fingerprint}"),
            leave: "Close",
            ..Words::default()
        },
        About::Confirm { text } => Words {
            dialog: TEXT,
            title: "Do you allow this?",
            text: "SSH, or a program it works with, asks:",
            quote: text.clone(),
            yes: "Allow",
            leave: "Cancel",
            ..Words::default()
        },
        About::Notice { text } => Words {
            dialog: TEXT,
            title: "SSH has something to say",
            text: "This closes by itself when it is over.",
            quote: text.clone(),
            leave: "Close",
            ..Words::default()
        },
    })
}

/// A user's name, short enough to leave the server in sight.
fn cut(user: &str) -> String {
    let whole = shown::line(user);
    match whole.char_indices().nth(USER_SHOWN) {
        Some((end, _)) => format!("{}…", &whole[..end]),
        None => whole,
    }
}

/// What is good to know about the name of a server.
fn of_name(host: &str, is_of_a_remote: bool) -> String {
    let not_a_remote = (!is_of_a_remote).then(|| NOT_A_REMOTE.to_owned());
    let looks_alike = (!host.is_ascii()).then(|| {
        let says = "This name has letters that can look like others, so it may not be the server you think of.";
        match Host::parse(host) {
            Ok(plain) => format!("{says} In plain letters it is {}.", plain.name()),
            Err(_) => says.to_owned(),
        }
    });
    not_a_remote.into_iter().chain(looks_alike).collect::<Vec<_>>().join("\n")
}

fn of_host(host: &UnknownHost) -> Words {
    let port = host.port.map(|port| format!(", port {port}")).unwrap_or_default();
    let address = host.address.as_ref().filter(|address| **address != host.host).map(|address| format!(" ({address})")).unwrap_or_default();
    Words {
        dialog: HOST,
        title: "Connect to this server?",
        text: "This computer does not know its key yet. Compare the fingerprint with the one that the owner of the server publishes. If it is another one, \
               do not connect: somebody could stand in between.",
        subject: format!("{}{port}{address}", host.host),
        key_kind: host.key_kind.clone(),
        fingerprint: host.fingerprint.clone(),
        warning: if host.other_kinds_known {
            "This computer knows a key of another kind for this server. The owner may have added this one, or somebody else answers in its place.".to_owned()
        } else {
            String::new()
        },
        hint: of_name(&host.host, host.is_of_a_remote),
        details: host.more.clone(),
        yes: "Connect",
        leave: "Cancel",
        ..Words::default()
    }
}

/// What a failure says to the user. A server with another key than before is never asked about, and a service never for a password, so here stands why,
/// and what can be done.
pub(crate) fn of_failure(failure: &Failure) -> String {
    match &failure.kind {
        FailureKind::HostChanged(host) => changed_key(host),
        // So `ssh` says it; over https it has other words.
        FailureKind::SignIn(host) if failure.details.contains(": Permission denied (") => {
            if open::core().is_some_and(|core| core.takes_no_password(host)) { no_key(host) } else { failure.to_string() }
        }
        _ => failure.to_string(),
    }
}

/// Every SSH server that is reached can write what `ssh` says of a changed key, about any other server. The core compares the name with the addresses it went
/// to, and leaves it out if it is not certain. Then none is named here either: somebody could take a good key out of their list.
fn changed_key(host: &str) -> String {
    if host.is_empty() {
        return "SSH says that a server has another key than before. Somebody could be in between. Which server it is, is not certain: one you reached can \
                write such words too. Ask whoever runs yours before you change anything."
            .to_owned();
    }
    format!(
        "The server {} has another key than before. Somebody could be in between. So nothing was sent to it, and the new key can't be accepted here. Ask \
         whoever runs the server. If they changed it, take the old key out of the file known_hosts; you are then asked about the new one.",
        shown::line(host)
    )
}

/// A service that took none of the user's keys. If it wanted a password instead, nobody was asked for it.
fn no_key(host: &str) -> String {
    format!(
        "{} took none of your SSH keys. A password is never sent there over SSH, so you were not asked for one. Add your public key to your account on its \
         website, or use the https address of the repository.",
        shown::line(host)
    )
}

/// A server has another key than before, and nobody asked for anything: a banner, which leads to what it means.
pub(crate) fn changed_in_background(failure: &Failure) {
    let text = of_failure(failure);
    let act: Act = Arc::new(move || notices::trouble("A server has another key than before.", &text));
    notices::show(
        Banner::new(Kind::Warning, "A server has another key than before. Somebody could be in between.")
            .with_action("What to do…", act)
            .about("host-key"),
    );
}

#[cfg(test)]
mod tests {
    use asya_for_git_core::KeyFile;

    use super::*;

    const PRINT: &str = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";

    fn host() -> UnknownHost {
        UnknownHost {
            host: "git.example".into(),
            port: None,
            address: Some("192.0.2.1".into()),
            key_kind: "ED25519".into(),
            fingerprint: PRINT.into(),
            other_kinds_known: false,
            more: "This key is not known by any other names.".into(),
            is_of_a_remote: true,
        }
    }

    fn passphrase(again: bool) -> About {
        About::Passphrase { key: None, name: "/home/mara/.ssh/id".into(), again }
    }

    fn password(user: &str, host: &str) -> About {
        About::Password { user: user.into(), host: host.into(), is_of_a_remote: true, again: false }
    }

    /// One of each kind that can come.
    fn all() -> Vec<About> {
        vec![
            About::UnknownHost(host()),
            passphrase(false),
            password("mara", "git.example"),
            About::Pin { kind: "ED25519-SK".into(), name: None },
            About::Touch { kind: "ED25519-SK".into(), fingerprint: PRINT.into() },
            About::Confirm { text: "Use the key?".into() },
            About::Notice { text: "Look at your phone".into() },
            About::Other { text: "Code: ".into(), warning: None },
        ]
    }

    fn waiting(number: u64) -> Waiting {
        Waiting { number, repository: None, words: words(&passphrase(false)).unwrap() }
    }

    #[test]
    fn one_after_the_other_and_each_answer_once() {
        let mut queue = Queue(VecDeque::new());
        assert_eq!(queue.first(), None);
        queue.add(waiting(4));
        queue.add(waiting(5));
        queue.add(waiting(6));
        assert_eq!(queue.first(), Some((4, SECRET)));
        assert!(queue.take(5), "one that still waits goes too");
        assert!(queue.take(4) && !queue.take(4), "pressed twice, it counts once");
        assert_eq!(queue.first(), Some((6, SECRET)));
        assert!(queue.take(6) && !queue.take(9));
        assert_eq!(queue.first(), None);
    }

    /// The only test that uses the one of the app.
    #[test]
    fn the_window_opens_the_dialog_of_whoever_is_first() {
        let wanted = || {
            let all = open::take_wanted().into_iter().filter(|want| want.dialog.starts_with("asked-"));
            all.map(|want| (want.dialog, want.text)).collect::<Vec<_>>()
        };
        ask(1, None, &About::UnknownHost(host()));
        ask(2, Some(RepositoryId(77)), &passphrase(false));
        ask(3, None, &About::Notice { text: "Look".into() });
        assert_eq!(wanted(), [(HOST, "1".to_owned())], "the others wait");
        assert_eq!((shown().number, shown().elsewhere.as_str()), (Some(1), "This is for the repository that is being cloned."));
        // It ended before its dialog was there.
        no_more(1);
        assert_eq!(wanted(), [(SECRET, "2".to_owned())]);
        assert_eq!(shown().elsewhere, "This is for a repository that is not open now.");
        no_more(3);
        assert!(wanted().is_empty(), "the one that is shown stays");
        assert!(!answer_text(2, "x".repeat(LONGEST + 1).into(), false));
        assert_eq!(shown().number, Some(2), "it is asked until there is an answer");
        answer(1, Reply::Yes);
        assert_eq!(shown().number, Some(2), "a late answer reaches no other question");
        assert!(answer_text(2, "a b".to_owned().into(), true));
        assert_eq!((shown(), wanted()), (Shown::default(), Vec::new()));
    }

    #[test]
    fn every_kind_has_a_dialog_that_can_be_left() {
        for about in all() {
            let words = words(&about).unwrap();
            assert!([HOST, SECRET, TEXT].contains(&words.dialog), "{about:?}");
            assert!(!words.title.is_empty() && !words.text.is_empty() && !words.leave.is_empty(), "{about:?}");
            assert_eq!(words.field.is_empty(), words.dialog != SECRET, "{about:?}");
            // What only has to be read or done has nothing to answer.
            assert_eq!(words.yes.is_empty(), matches!(about, About::Touch { .. } | About::Notice { .. }), "{about:?}");
            assert_eq!(notice(&about), Some((words.title, "Git waits for your answer.")), "a locked screen shows it");
            // What is typed for a server, or for nobody knows whom, is never typed by accident.
            assert_eq!(words.starts_in_field, matches!(about, About::Passphrase { .. } | About::Pin { .. }), "{about:?}");
        }
    }

    /// With `app/tests/typed_fields.rs`, which reads the QML.
    #[test]
    fn no_field_asks_for_something_of_a_service() {
        for about in all() {
            let words = words(&about).unwrap();
            for asks in [words.title, words.text, words.field] {
                assert!(!asks.to_lowercase().contains("token") && !asks.contains("app password"), "{asks}");
            }
            // Where a server asks, it is said.
            assert_eq!(words.warning.contains("token"), matches!(about, About::Password { .. } | About::Other { .. }), "{about:?}");
        }
    }

    #[test]
    fn a_server_is_named_with_all_that_is_known() {
        let words = of_host(&host());
        assert_eq!(
            (words.subject.as_str(), words.key_kind.as_str(), words.fingerprint.as_str()),
            ("git.example (192.0.2.1)", "ED25519", PRINT)
        );
        assert!(words.warning.is_empty() && words.hint.is_empty());
        let odd = UnknownHost { port: Some(2222), address: None, other_kinds_known: true, is_of_a_remote: false, ..host() };
        let words = of_host(&odd);
        assert_eq!(words.subject, "git.example, port 2222");
        assert!(!words.warning.is_empty() && !words.hint.is_empty());
        let bare = UnknownHost { host: "192.0.2.1".into(), ..host() };
        assert_eq!(of_host(&bare).subject, "192.0.2.1", "an address is not said twice");
    }

    #[test]
    fn a_wrong_answer_is_said() {
        assert!(words(&passphrase(false)).unwrap().problem.is_empty());
        assert!(!words(&passphrase(true)).unwrap().problem.is_empty());
        let password = About::Password { user: "mara".into(), host: "git.example".into(), is_of_a_remote: true, again: true };
        assert!(!words(&password).unwrap().problem.is_empty());
    }

    #[test]
    fn only_the_passphrase_of_a_key_that_is_known_for_certain_can_be_remembered() {
        let with = |fingerprint: Option<&str>| {
            let key = KeyFile { path: "/home/mara/.ssh/id".into(), fingerprint: fingerprint.map(str::to_owned) };
            words(&About::Passphrase { key: Some(key), name: "/home/mara/.ssh/id".into(), again: false }).unwrap().can_remember
        };
        assert!(with(Some(PRINT)) && !with(None));
        assert!(!words(&passphrase(false)).unwrap().can_remember);
    }

    #[test]
    fn a_password_names_the_server_first_and_never_mixes_it_with_the_user() {
        let words = |about: &About| words(about).unwrap();
        let sly = words(&password("mara@github.com", "evil.example"));
        assert_eq!((sly.subject.as_str(), sly.user.as_str()), ("evil.example", "mara@github.com"));
        let long = words(&password(&"ü".repeat(500), "evil.example"));
        assert_eq!((long.subject.as_str(), long.user), ("evil.example", format!("{}…", "ü".repeat(USER_SHOWN))));
        assert_eq!(words(&password(&"m".repeat(USER_SHOWN), "git.example")).user, "m".repeat(USER_SHOWN));
        assert_eq!(words(&password("a\u{202e}b", "git.example")).user, "a\\u{202e}b");
        assert!(sly.hint.is_empty());
        let strange = About::Password { user: "mara".into(), host: "evil.example".into(), is_of_a_remote: false, again: false };
        assert_eq!(words(&strange).hint, NOT_A_REMOTE);
    }

    #[test]
    fn letters_that_look_like_others_are_told() {
        // The first letter is a Cyrillic one.
        let host = UnknownHost { host: "\u{430}pple.example".into(), ..host() };
        let hint = of_host(&host).hint;
        assert!(hint.contains("can look like others") && hint.contains("xn--") && !hint.contains(NOT_A_REMOTE), "{hint}");
        assert_eq!(words(&password("mara", &host.host)).unwrap().hint, hint);
        assert!(of_name("git.example", true).is_empty());
        assert_eq!(of_name(&host.host, false).lines().count(), 2);
    }

    #[test]
    fn what_ssh_says_about_who_asks_is_passed_on() {
        let other = About::Other { text: "Code: ".into(), warning: Some("It can be the server.") };
        let words = words(&other).unwrap();
        assert!(words.warning.starts_with("It can be the server.\n") && words.quote == "Code: " && !words.needs_text);
    }

    #[test]
    fn what_ssh_can_not_take_is_not_sent() {
        let fits = |text: &str| fits(&SecretString::from(text.to_owned()));
        assert!(fits("") && fits("a b ü") && fits(&"x".repeat(LONGEST)));
        // Bytes count, not letters.
        assert!(!fits(&"ü".repeat(LONGEST / 2 + 1)) && !fits("a\nb") && !fits("a\0"));
    }

    #[test]
    fn another_repository_is_named() {
        assert_eq!(elsewhere("lamp\u{202e}"), "This is for lamp\\u{202e}, not for what is open now.");
    }

    #[test]
    fn a_changed_key_is_explained_and_never_offered() {
        let failure = Failure::new(FailureKind::HostChanged("git.example".into()));
        let text = of_failure(&failure);
        assert!(text.starts_with(&failure.to_string()) && text.contains("can't be accepted here") && text.contains("known_hosts"));
        let other = Failure::new(FailureKind::Offline);
        assert_eq!(of_failure(&other), other.to_string());
        assert!(changed_key("git\u{202e}.example").contains("git\\u{202e}.example"));
    }

    #[test]
    fn a_server_that_is_not_certain_is_not_named_and_no_key_is_taken_out() {
        let text = of_failure(&Failure::new(FailureKind::HostChanged(String::new())));
        assert!(text.contains("is not certain"), "{text}");
        assert!(!text.contains("known_hosts") && !text.contains("nothing was sent"), "{text}");
    }

    #[test]
    fn a_service_that_took_no_key_says_why_nobody_was_asked() {
        let text = no_key("git\u{202e}hub.example");
        assert!(text.contains("\\u{202e}") && text.contains("never sent there over SSH") && text.contains("https address"), "{text}");
    }
}
