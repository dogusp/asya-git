//! What `git` and `ssh` ask while they run, and who answers: the account's sign-in by itself, a passphrase that is remembered too, all else the
//! user.

use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::Duration,
};

use asya_for_git_auth::{AuthError, Pass};
use asya_for_git_git::{Asking, Git};
use asya_for_git_helper::{About, Answer, Event as Asked, KeyFile, Question, Run, Ssh};
use asya_for_git_model::{AccountId, Failure, FailureKind, RemoteAddress, RepositoryId, Transport};
use secrecy::SecretString;
use tokio::{task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;

use crate::{Core, Event, app::Inner, lock};

/// What the user answers.
pub enum Reply {
    /// No, or the dialog was closed.
    No,
    /// Yes: this server is the right one.
    Yes,
    /// What was typed.
    Text {
        /// It.
        text: SecretString,
        /// Keep it in the credential store. Only for a passphrase whose key has a fingerprint; else nothing is kept.
        remember: bool,
    },
}

/// The questions that wait for the user.
#[derive(Default)]
pub(crate) struct Questions {
    last: u64,
    open: HashMap<u64, Question>,
}

/// The servers of the public services by their names for SSH. None of them takes a password there: whoever wants one is somebody else, or has no use
/// for it.
const OF_SERVICES: [&str; 6] = ["github.com", "ssh.github.com", "gitlab.com", "altssh.gitlab.com", "bitbucket.org", "altssh.bitbucket.org"];

/// A host as it is compared: `[git.example]:2222` is `git.example`.
fn bare(host: &str) -> String {
    let name = host.strip_prefix('[').and_then(|rest| rest.split_once(']')).map_or(host, |(name, _)| name);
    name.trim_end_matches('.').to_ascii_lowercase()
}

/// Whether this remote is at the host that `ssh` names.
fn is_at(remote: &RemoteAddress, host: &str) -> bool {
    remote.host().is_some_and(|named| bare(named) == bare(host))
}

/// `accounts` are the hosts where the user is signed in. Their password there is one of a service, which is typed in the browser alone.
fn takes_no_password(host: &str, mut accounts: impl Iterator<Item = String>) -> bool {
    let host = bare(host);
    OF_SERVICES.contains(&host.as_str()) || accounts.any(|account| bare(&account) == host)
}

/// Whether nobody is ever asked this. What a server asks in its own words begins with `(user@host) `. There a server of one's own may want a second factor,
/// but the public services want nothing. An `ssh` before 8.5, or one that nobody knows, asks for the password itself without a mark that it is certain.
fn is_never_asked(about: &About, accounts: impl Iterator<Item = String>) -> bool {
    match about {
        About::Password { host, .. } => takes_no_password(host, accounts),
        About::Other { text, .. } => {
            if let Some((_, host)) = text.trim_end().strip_suffix("'s password:").and_then(|before| before.rsplit_once('@')) {
                return takes_no_password(host, accounts);
            }
            text.strip_prefix('(')
                .and_then(|rest| rest.split_once(") ")?.0.rsplit_once('@'))
                .is_some_and(|(_, host)| takes_no_password(host, std::iter::empty()))
        }
        _ => false,
    }
}

/// A failure that says that a server has another key keeps the server's name only if every one of `remotes` that is reached over SSH is there, which are
/// those the run can have gone to: a server can write such words too, about another one, and the user would then take a good key out of their list.
pub(crate) fn compared(mut failure: Failure, remotes: &[RemoteAddress]) -> Failure {
    if let FailureKind::HostChanged(host) = &mut failure.kind {
        let over_ssh = || remotes.iter().filter(|remote| remote.transport() == Transport::Ssh);
        if over_ssh().next().is_none() || !over_ssh().all(|remote| is_at(remote, host)) {
            host.clear();
        }
    }
    failure
}

fn hosts_of_accounts(core: &Inner) -> Vec<String> {
    core.parts.store.state().accounts().iter().map(|saved| saved.account.id.host.name().to_owned()).collect()
}

impl Core {
    /// Whether this host is one of a service, where a password over SSH is never asked for.
    #[must_use]
    pub fn takes_no_password(&self, host: &str) -> bool {
        takes_no_password(host, hosts_of_accounts(&self.0).into_iter())
    }
}

/// What git said at its end is waited for this long. A sign-in that is being renewed goes on by itself after that.
const LAST_WORDS: Duration = Duration::from_secs(3);

/// The way to ask, for one run of git. Nobody answers once this is dropped, and every question that is open then closes.
pub(crate) struct Attended {
    pub(crate) asking: Asking,
    /// The run has ended. What it said before is still heard.
    over: CancellationToken,
    task: JoinHandle<()>,
}

impl Drop for Attended {
    fn drop(&mut self) {
        self.over.cancel();
    }
}

impl Attended {
    /// Git has ended. The last it said is mostly that it did not take the sign-in, and that has to be known before anybody tries again.
    pub(crate) async fn finish(mut self) {
        self.over.cancel();
        if timeout(LAST_WORDS, &mut self.task).await.is_err() {
            tracing::warn!("what git said at its end is still looked at");
        }
    }
}

/// Where a remembered passphrase is. The fingerprint is public.
fn place(key: Option<&KeyFile>) -> Option<String> {
    Some(format!("ssh-passphrase:{}", key?.fingerprint.as_ref()?))
}

/// Opens the way for one run of `git`. Without `asks` the user is asked nothing: what only they could answer is declined. None if there is no helper, or no
/// door for it: then only the user's own setup answers.
pub(crate) fn attend(
    core: &Arc<Inner>,
    git: &Git,
    repository: Option<RepositoryId>,
    account: Option<AccountId>,
    remotes: Vec<RemoteAddress>,
    ssh: Ssh,
    asks: bool,
) -> Result<Option<Attended>, Failure> {
    let (Some(helper), Some(desk)) = (core.parts.helper.clone(), core.desk()) else { return Ok(None) };
    // In a Flatpak git runs outside and knows the helper by another name, which can change while the app runs.
    let helper = git.name_of(&helper);
    let failed = |error: &dyn std::fmt::Display| Failure::with_details(FailureKind::Unknown, error.to_string());
    let mut run = desk.run(account, remotes.clone(), ssh).map_err(|error| failed(&error))?;
    let settings = match run.settings(&helper) {
        Ok(settings) => settings,
        Err(error) => {
            // Git can't be told to ask us for this server alone, so our sign-in stays out of it. The user's own setup may still do.
            (core.parts.tell)(Event::Background(repository, failed(&error)));
            run = desk.run(None, remotes, ssh).map_err(|error| failed(&error))?;
            Vec::new()
        }
    };
    let asking = Asking { helper, address: run.address().to_owned(), key: run.key().clone(), settings };
    let over = CancellationToken::new();
    let task = tokio::spawn(listen(Arc::clone(core), repository, run, asks, over.clone()));
    Ok(Some(Attended { asking, over, task }))
}

async fn listen(core: Arc<Inner>, repository: Option<RepositoryId>, mut run: Run, asks: bool, over: CancellationToken) {
    // The one that was given last, to say which was refused.
    let mut given: Option<Pass> = None;
    // The password store did not open. It can have asked the user for that, and asks once for a run.
    let mut is_store_closed = false;
    loop {
        let event = tokio::select! {
            // What was said before the end is heard first.
            biased;
            event = run.next() => event,
            () = over.cancelled() => None,
        };
        let Some(event) = event else { return };
        match event {
            Asked::Asked(question) => match question.about.clone() {
                About::SignIn { account, remote } => given = sign_in(&core, question, &account, &remote).await.or(given),
                About::Passphrase { key, again, .. } => {
                    if let Some(question) = remembered(&core, question, key.as_ref(), again, &mut is_store_closed).await {
                        to_the_user(&core, repository, question, asks);
                    }
                }
                about if is_never_asked(&about, hosts_of_accounts(&core).into_iter()) => {
                    // Why, the app says with the failure that follows.
                    tracing::info!("a service wanted a password over SSH; nobody was asked");
                    question.decline();
                }
                _ => to_the_user(&core, repository, question, asks),
            },
            Asked::Accepted(_) => {}
            Asked::Refused(account) => {
                if let Some(pass) = given.take() {
                    core.accounts.refused(&account, &pass).await;
                }
            }
            Asked::HostKeyDiffers { host, is_of_a_remote, .. } => {
                let host = if is_of_a_remote { host } else { String::new() };
                (core.parts.tell)(Event::Background(repository, Failure::new(FailureKind::HostChanged(host))));
            }
        }
    }
}

async fn sign_in(core: &Inner, question: Question, account: &AccountId, remote: &RemoteAddress) -> Option<Pass> {
    match core.accounts.for_git(account, remote).await {
        Ok(pass) => {
            let answer = Answer::SignIn { user: pass.user().to_owned(), token: SecretString::from(pass.token().expose().to_owned()) };
            if let Err(error) = question.answer(answer) {
                tracing::warn!(%error, "git did not get the sign-in");
            }
            Some(pass)
        }
        Err(error) => {
            tracing::warn!(%error, "there is no sign-in for git");
            question.decline();
            if error == AuthError::SignInAgain {
                (core.parts.tell)(Event::SignInAgain(account.clone()));
            }
            None
        }
    }
}

/// Answers with the remembered passphrase. Gives the question back if there is none, or if it is wrong.
async fn remembered(core: &Inner, question: Question, key: Option<&KeyFile>, again: bool, is_store_closed: &mut bool) -> Option<Question> {
    let Some(place) = place(key) else { return Some(question) };
    if *is_store_closed {
        return Some(question);
    }
    let secrets = &core.parts.secrets;
    if again {
        // It was remembered and is wrong, or was typed wrong and is remembered since.
        if let Err(error) = secrets.delete(&place).await {
            tracing::warn!(%error, "a wrong passphrase is still remembered");
        }
        return Some(question);
    }
    let text = match secrets.read(&place).await {
        Ok(Some(text)) => text,
        Ok(None) => return Some(question),
        Err(error) => {
            tracing::info!(%error, "no passphrase can be remembered");
            *is_store_closed = true;
            return Some(question);
        }
    };
    if let Err(error) = question.answer(Answer::Text(text)) {
        tracing::warn!(%error, "the remembered passphrase can't be used");
    }
    None
}

fn to_the_user(core: &Arc<Inner>, repository: Option<RepositoryId>, question: Question, asks: bool) {
    if !asks {
        question.decline();
        return;
    }
    let (about, gone) = (question.about.clone(), question.gone());
    let number = {
        let mut questions = lock(&core.questions);
        questions.last += 1;
        let number = questions.last;
        questions.open.insert(number, question);
        number
    };
    (core.parts.tell)(Event::Asked { number, repository, about });
    let core = Arc::clone(core);
    tokio::spawn(async move {
        gone.cancelled().await;
        lock(&core.questions).open.remove(&number);
        (core.parts.tell)(Event::AskedNoMore(number));
    });
}

/// The user answered. One that nobody waits for any more is no error.
pub(crate) async fn answer(core: &Inner, number: u64, reply: Reply) {
    let taken = take(&core.questions, number);
    let Some(question) = taken else { return };
    let (answer, kept) = match reply {
        Reply::No => return question.decline(),
        Reply::Yes => (Answer::Yes, None),
        Reply::Text { text, remember } => {
            let place = match &question.about {
                About::Passphrase { key, .. } if remember => place(key.as_ref()),
                _ => None,
            };
            (Answer::Text(text.clone()), place.map(|place| (place, text)))
        }
    };
    if let Err(error) = question.answer(answer) {
        tracing::warn!(%error, "an answer could not be passed on");
        return;
    }
    if let Some((place, text)) = kept
        && let Err(error) = core.parts.secrets.write(&place, "Asya for Git: passphrase of an SSH key", &text).await
    {
        let failure = Failure::with_details(FailureKind::Unknown, format!("The passphrase is not remembered: {error}"));
        (core.parts.tell)(Event::Background(None, failure));
    }
}

fn take(questions: &Mutex<Questions>, number: u64) -> Option<Question> {
    lock(questions).open.remove(&number)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_passphrase_is_kept_only_under_a_fingerprint() {
        let key = |fingerprint: Option<&str>| KeyFile { path: "/keys/id".into(), fingerprint: fingerprint.map(str::to_owned) };
        assert_eq!(place(Some(&key(Some("SHA256:abc")))).as_deref(), Some("ssh-passphrase:SHA256:abc"));
        assert_eq!(place(Some(&key(None))), None);
        assert_eq!(place(None), None);
    }

    fn password(host: &str) -> About {
        About::Password { user: "git".into(), host: host.into(), is_of_a_remote: true, again: false }
    }

    #[test]
    fn nobody_types_the_password_of_a_service() {
        let is_declined = |about: &About| is_never_asked(about, std::iter::once("Git.Example".to_owned()));
        for host in OF_SERVICES.into_iter().chain(["GitHub.com", "github.com.", "git.example"]) {
            assert!(is_declined(&password(host)), "{host}");
        }
        for host in ["boats.example", "github.com.evil.example", "notgithub.com"] {
            assert!(!is_declined(&password(host)), "{host}");
        }
        // The server decides, not a name that looks like one.
        let about = About::Password { user: "mara@github.com".into(), host: "boats.example".into(), is_of_a_remote: true, again: false };
        assert!(!is_declined(&about));
    }

    #[test]
    fn a_service_asks_nothing_in_its_own_words_and_a_server_of_ones_own_may() {
        let is_declined =
            |text: &str| is_never_asked(&About::Other { text: text.into(), warning: None }, std::iter::once("git.example".to_owned()));
        assert!(is_declined("(git@github.com) Password: ") && is_declined("(git@altssh.gitlab.com) Token: "));
        // As an older `ssh` asks for the password itself.
        assert!(is_declined("git@github.com's password: ") && is_declined("mara@git.example's password: "));
        assert!(!is_declined("git@boats.example's password: "));
        for text in
            ["(mara@git.example) Code: ", "(mara@github.com@boats.example) Password: ", "Password: ", "github.com) ", "(github.com) "]
        {
            assert!(!is_declined(text), "{text}");
        }
    }

    #[test]
    fn a_server_is_named_only_if_the_run_went_there() {
        let remotes = [
            RemoteAddress::parse("ssh://git@Git.example:2222/a/b.git").unwrap(),
            RemoteAddress::parse("https://github.com/a/b.git").unwrap(),
        ];
        let named = |host: &str| match compared(Failure::with_details(FailureKind::HostChanged(host.into()), "said"), &remotes) {
            Failure { kind: FailureKind::HostChanged(host), details } if details == "said" => host,
            other => panic!("{other:?}"),
        };
        assert_eq!(named("[git.example]:2222"), "[git.example]:2222");
        assert_eq!(named("git.example"), "git.example");
        // Over https there is no such key.
        assert_eq!((named("github.com"), named("other.example"), named("")), (String::new(), String::new(), String::new()));
        // Of two servers each can write this about the other.
        let two = [remotes[0].clone(), RemoteAddress::parse("git@evil.example:a/b.git").unwrap()];
        let failure = Failure::new(FailureKind::HostChanged("git.example".into()));
        assert_eq!(compared(failure.clone(), &two).kind, FailureKind::HostChanged(String::new()));
        assert_eq!(compared(failure, &[]).kind, FailureKind::HostChanged(String::new()));
        let other = Failure::new(FailureKind::Offline);
        assert_eq!(compared(other.clone(), &remotes).kind, other.kind);
    }
}
