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
use asya_for_git_model::{AccountId, Failure, FailureKind, RemoteAddress, RepositoryId};
use secrecy::SecretString;
use tokio::{task::JoinHandle, time::timeout};
use tokio_util::sync::CancellationToken;

use crate::{Event, app::Inner, lock};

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
                    if let Some(question) = remembered(&core, question, key.as_ref(), again).await {
                        to_the_user(&core, repository, question, asks);
                    }
                }
                _ => to_the_user(&core, repository, question, asks),
            },
            Asked::Accepted(_) => {}
            Asked::Refused(account) => {
                if let Some(pass) = given.take() {
                    core.accounts.refused(&account, &pass).await;
                }
            }
            Asked::HostKeyDiffers { host, .. } => {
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
async fn remembered(core: &Inner, question: Question, key: Option<&KeyFile>, again: bool) -> Option<Question> {
    let Some(place) = place(key) else { return Some(question) };
    let secrets = &core.parts.secrets;
    if again {
        // It was remembered and is wrong, or was typed wrong and is remembered since.
        if let Err(error) = secrets.delete(&place).await {
            tracing::warn!(%error, "a wrong passphrase is still remembered");
        }
        return Some(question);
    }
    let Ok(Some(text)) = secrets.read(&place).await else { return Some(question) };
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
}
