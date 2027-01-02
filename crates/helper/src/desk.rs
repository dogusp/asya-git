//! The app's side: where `git` and `ssh` ask, and who may ask what.

use std::{
    collections::HashSet,
    ffi::{OsStr, OsString},
    io,
    path::Path,
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::Duration,
};

use asya_for_git_model::{AccountId, RemoteAddress, Transport};
use secrecy::{ExposeSecret as _, SecretString};
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _},
    sync::{Semaphore, mpsc, oneshot},
    task::{JoinHandle, spawn_blocking},
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use crate::{
    key_file::{self, KeyFile},
    prompt::{self, Read, UnknownHost, shown},
    rule::{self, NoSetting},
    ssh::Ssh,
    wire::{self, Action, Asked, Bytes, Call, Prompt, Reply, Request},
};

#[cfg(unix)]
#[path = "desk/unix.rs"]
mod door;
#[cfg(windows)]
#[path = "desk/windows.rs"]
mod door;

/// How long the program may take to say what it wants, and to take the answer.
const PATIENCE: Duration = Duration::from_secs(5);
/// How many are listened to at once. Git LFS asks for several files at a time; more than this is no `git`.
const AT_ONCE: usize = 64;
/// How many events wait until they are looked at.
const QUEUE: usize = 16;
/// `ssh` reads this much of an answer, in bytes, and passes on the rest to nobody.
const ANSWER_MAX: usize = 1023;
/// The longest name and token.
const USER_MAX: usize = 1024;
const TOKEN_MAX: usize = 16 * 1024;
/// So many times in a row the server may refuse the sign-in within one run. After that, asking again would go round for ever.
const REFUSALS: u32 = 2;
/// Beside a question that `ssh` doesn't say who asks it.
const NOBODY_SAYS_WHO: &str = "The SSH on this computer does not say who asks this, and it can be the server. What you type may go there.";

/// Where the small program finds the app. One for the whole app; it ends when it is dropped, and every run with it.
#[derive(Debug)]
pub struct Desk {
    address: OsString,
    runs: Arc<Runs>,
    listener: JoinHandle<()>,
}

/// The runs whose keys count.
#[derive(Debug, Default)]
struct Runs(Mutex<Vec<Arc<Asker>>>);

/// One run of `git` with everything it starts.
#[derive(Debug)]
struct Asker {
    key: SecretString,
    account: Option<AccountId>,
    remotes: Vec<RemoteAddress>,
    ssh: Ssh,
    events: mpsc::Sender<Event>,
    over: CancellationToken,
    memory: Mutex<Memory>,
}

/// What happened in a run so far.
#[derive(Debug, Default)]
struct Memory {
    /// The questions that may come again if the answer was wrong, with who asked them.
    asked: HashSet<(Option<u32>, String)>,
    /// `git` has the account's sign-in.
    gave: bool,
    refused: u32,
}

/// Lets one run of `git` ask. Its address, key and settings go into that run; what it asks comes from [`Run::next`]. Drop it when `git` has ended.
#[derive(Debug)]
pub struct Run {
    address: OsString,
    runs: Arc<Runs>,
    asker: Arc<Asker>,
    events: mpsc::Receiver<Event>,
}

/// What a run brings.
#[derive(Debug)]
pub enum Event {
    /// Somebody waits for an answer.
    Asked(Question),
    /// The server took the sign-in that was given.
    Accepted(AccountId),
    /// The server did not take it. Tell it to `Accounts::refused`; `git` may ask once more.
    Refused(AccountId),
    /// The host is known, but its network address is known with another key. Nobody is asked: the connection was refused.
    HostKeyDiffers {
        /// Its name.
        host: String,
        /// The network address.
        address: String,
        /// Whether a remote of the run names this host, as in [`UnknownHost::is_of_a_remote`].
        is_of_a_remote: bool,
    },
}

/// A question that waits. Dropping it says no.
#[derive(Debug)]
pub struct Question {
    /// What is wanted.
    pub about: About,
    reply: oneshot::Sender<Reply>,
    gone: CancellationToken,
}

/// What is wanted. Texts have their hidden characters made visible; they are to be shown as plain text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum About {
    /// Name and token of the account, for a remote that belongs to its server. Answer: [`Answer::SignIn`].
    SignIn {
        /// The run's account.
        account: AccountId,
        /// For `Accounts::for_git`. Its path is made up if `git` did not say one.
        remote: RemoteAddress,
    },
    /// Whether this is the right server. Answer: [`Answer::Yes`].
    UnknownHost(UnknownHost),
    /// The passphrase of a key of the user's. Answer: [`Answer::Text`].
    Passphrase {
        /// The key, if it is known for certain. Only then a passphrase can be looked up or remembered.
        key: Option<KeyFile>,
        /// The path as it is shown. Empty if nothing is known of it.
        name: String,
        /// The last answer was wrong. A remembered one is then wrong too.
        again: bool,
    },
    /// The user's password at an SSH server. Answer: [`Answer::Text`].
    Password {
        /// The name there. It stands in the remote's address, so it can be a stranger's, look like a server and have any length.
        user: String,
        /// The server.
        host: String,
        /// Whether a remote of the run names this host, as in [`UnknownHost::is_of_a_remote`].
        is_of_a_remote: bool,
        /// The last answer was wrong.
        again: bool,
    },
    /// The PIN of a security key. Answer: [`Answer::Text`].
    Pin {
        /// `ED25519-SK`…
        kind: String,
        /// The key's file, if it is known.
        name: Option<String>,
    },
    /// The security key waits to be touched. There is nothing to answer; it is [gone](Question::gone) when that happened.
    Touch {
        /// `ED25519-SK`…
        kind: String,
        /// `SHA256:…`
        fingerprint: String,
    },
    /// Yes or no. Answer: [`Answer::Yes`].
    Confirm {
        /// The question.
        text: String,
    },
    /// Something to read until it is [gone](Question::gone).
    Notice {
        /// The text.
        text: String,
    },
    /// Anything else, often a server's own words. Answer: [`Answer::Text`]. Nothing remembered belongs here.
    Other {
        /// The question.
        text: String,
        /// A sentence to show beside it, if there is something the user has to know before typing.
        warning: Option<&'static str>,
    },
}

/// An answer. No is said with [`Question::decline`].
#[derive(Debug, Clone)]
pub enum Answer {
    /// Yes.
    Yes,
    /// What was typed or remembered.
    Text(SecretString),
    /// Name and token.
    SignIn {
        /// The name.
        user: String,
        /// The token.
        token: SecretString,
    },
}

/// An answer that can't be passed on. The question then counts as declined.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum WrongAnswer {
    /// Such as a yes to a question for a passphrase.
    #[error("this is no answer to the question")]
    Kind,
    /// It is empty, longer than `git` or `ssh` takes, or has a character that would end it.
    #[error("this can't be passed on: it is too long or has a line break in it")]
    Unusable,
}

impl Desk {
    /// Opens a door that only programs of this user reach. Call it inside a Tokio runtime.
    ///
    /// # Errors
    /// If the system gives no socket or pipe, or no random numbers.
    pub fn open() -> io::Result<Self> {
        let door = door::Door::open(&random()?)?;
        let (address, runs) = (door.address().to_owned(), Arc::<Runs>::default());
        let listener = tokio::spawn(listen(door, Arc::clone(&runs)));
        Ok(Self { address, runs, listener })
    }

    /// Lets one run of `git` ask. `account` is the one chosen for the repository: its sign-in is given to its own server and nowhere else. Without one
    /// only the user's own setup answers over https; that is also the way when the engine must not give it, such as in a repository that switches the
    /// check of certificates off. `remotes` are those of the repository.
    ///
    /// `ssh` is the one that this run would start. An old or unknown one doesn't say when a server asks. Then every question for a passphrase, password
    /// or PIN is [`About::Other`], and the user's own askpass program is not started, as it could give the server a password it has stored.
    ///
    /// # Errors
    /// If the system gives no random numbers.
    pub fn run(&self, account: Option<AccountId>, remotes: Vec<RemoteAddress>, ssh: Ssh) -> io::Result<Run> {
        let (sender, events) = mpsc::channel(QUEUE);
        let asker = Arc::new(Asker {
            key: random()?.into(),
            account,
            remotes,
            ssh,
            events: sender,
            over: CancellationToken::new(),
            memory: Mutex::default(),
        });
        self.runs.lock().push(Arc::clone(&asker));
        Ok(Run { address: self.address.clone(), runs: Arc::clone(&self.runs), asker, events })
    }
}

impl Drop for Desk {
    fn drop(&mut self) {
        self.listener.abort();
        for asker in self.runs.lock().drain(..) {
            asker.over.cancel();
        }
    }
}

impl Runs {
    fn lock(&self) -> MutexGuard<'_, Vec<Arc<Asker>>> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn find(&self, key: &SecretString) -> Option<Arc<Asker>> {
        self.lock().iter().find(|asker| same(asker.key.expose_secret(), key.expose_secret())).map(Arc::clone)
    }
}

impl Run {
    /// For [`crate::ADDRESS`].
    #[must_use]
    pub fn address(&self) -> &OsStr {
        &self.address
    }

    /// For [`crate::KEY`].
    #[must_use]
    pub fn key(&self) -> &SecretString {
        &self.asker.key
    }

    /// The settings of `git` that make `helper`, the whole path of `asya-for-git-helper`, the only credential helper for the account's server. They
    /// belong after all others, into `GIT_CONFIG_COUNT` and its variables. The user's own helpers stay as they are for every other server. Empty
    /// without an account.
    ///
    /// # Errors
    /// [`NoSetting`] if the server's name can't be written there. The run would then be one without a sign-in, so the user is told.
    pub fn settings(&self, helper: &Path) -> Result<Vec<(String, OsString)>, NoSetting> {
        self.asker.account.as_ref().map_or_else(|| Ok(Vec::new()), |account| rule::settings(&account.host, helper))
    }

    /// What comes next. None when the [`Desk`] is gone. It may be dropped and called again; nothing is lost.
    pub async fn next(&mut self) -> Option<Event> {
        loop {
            let event = tokio::select! {
                // The end comes first: a question from before it needs no dialog any more.
                biased;
                () = self.asker.over.cancelled() => return None,
                event = self.events.recv() => event?,
            };
            // Whoever asked may have ended meanwhile.
            if !matches!(&event, Event::Asked(question) if question.gone.is_cancelled()) {
                return Some(event);
            }
        }
    }
}

impl Drop for Run {
    fn drop(&mut self) {
        self.runs.lock().retain(|asker| !Arc::ptr_eq(asker, &self.asker));
        self.asker.over.cancel();
    }
}

impl Question {
    /// Answers it.
    ///
    /// # Errors
    /// [`WrongAnswer`]; the question is then declined. An answer nobody waits for any more is no error.
    pub fn answer(self, answer: Answer) -> Result<(), WrongAnswer> {
        let reply = fitting(&self.about, answer)?;
        let _ = self.reply.send(reply);
        Ok(())
    }

    /// Says no, or that there is nothing to give. `git` and `ssh` go on without, and mostly fail.
    pub fn decline(self) {
        drop(self);
    }

    /// Is cancelled when nobody waits for the answer any more: it was given, the program ended, or the run did. The window closes its dialog then.
    #[must_use]
    pub fn gone(&self) -> CancellationToken {
        self.gone.clone()
    }
}

/// The answer as it goes out, if it is one to this question.
fn fitting(about: &About, answer: Answer) -> Result<Reply, WrongAnswer> {
    match (about, answer) {
        (About::SignIn { .. }, Answer::SignIn { user, token }) => {
            let is_line = |text: &str, longest| !text.is_empty() && text.len() <= longest && !text.contains(char::is_control);
            let is_good = is_line(&user, USER_MAX) && is_line(token.expose_secret(), TOKEN_MAX);
            if is_good { Ok(Reply::SignIn { user, token }) } else { Err(WrongAnswer::Unusable) }
        }
        // The fingerprint that was shown and not only a yes: `ssh` compares it once more.
        (About::UnknownHost(host), Answer::Yes) => Ok(Reply::Text(host.fingerprint.as_str().into())),
        (About::Confirm { .. } | About::Touch { .. } | About::Notice { .. }, Answer::Yes) => Ok(Reply::Yes),
        (About::Passphrase { .. } | About::Password { .. } | About::Pin { .. } | About::Other { .. }, Answer::Text(text)) => {
            let is_good = text.expose_secret().len() <= ANSWER_MAX && !text.expose_secret().contains(['\n', '\r', '\0']);
            if is_good { Ok(Reply::Text(text)) } else { Err(WrongAnswer::Unusable) }
        }
        _ => Err(WrongAnswer::Kind),
    }
}

async fn listen(mut door: door::Door, runs: Arc<Runs>) {
    let places = Arc::new(Semaphore::new(AT_ONCE));
    loop {
        // It is never closed.
        let Ok(place) = Arc::clone(&places).acquire_owned().await else { return };
        match door.next().await {
            Ok(visitor) => {
                let runs = Arc::clone(&runs);
                tokio::spawn(async move {
                    if let Err(error) = attend(visitor, &runs).await {
                        tracing::info!(%error, "a question of git or ssh was not heard to its end");
                    }
                    drop(place);
                });
            }
            Err(error) => {
                tracing::warn!(%error, "git and ssh can't ask now");
                sleep(PATIENCE).await;
            }
        }
    }
}

/// One visitor with one question.
async fn attend(mut visitor: impl AsyncRead + AsyncWrite + Unpin, runs: &Runs) -> io::Result<()> {
    let call = timeout(PATIENCE, wire::hear(&mut visitor)).await??;
    let Call { key, request } = Call::read(&call).ok_or(io::ErrorKind::InvalidData)?;
    let asker = runs.find(&key).ok_or(io::ErrorKind::PermissionDenied)?;
    say(&mut visitor, &Reply::Taken).await?;
    let reply = tokio::select! {
        // In this order: an answer that comes together with the end of the run is not given any more.
        biased;
        () = asker.over.cancelled() => Reply::No,
        // It says nothing more, so this is its end.
        _ = visitor.read_u8() => return Ok(()),
        reply = asker.decide(request) => reply,
    };
    say(&mut visitor, &reply).await?;
    if matches!(reply, Reply::Own) {
        // As long as the user's own program asks. When the run ends, the program sees this connection end, and ends the other one.
        tokio::select! {
            () = asker.over.cancelled() => {}
            _ = visitor.read_u8() => {}
        }
        return Ok(());
    }
    // Until it has read everything: a pipe that is closed before could take the answer with it.
    let _ = timeout(PATIENCE, visitor.read_u8()).await;
    Ok(())
}

async fn say(visitor: &mut (impl AsyncWrite + Unpin), reply: &Reply) -> io::Result<()> {
    let message: Bytes = reply.write().ok_or(io::ErrorKind::InvalidData)?;
    timeout(PATIENCE, async {
        visitor.write_all(&message).await?;
        visitor.flush().await
    })
    .await?
}

impl Asker {
    fn memory(&self) -> MutexGuard<'_, Memory> {
        self.memory.lock().unwrap_or_else(PoisonError::into_inner)
    }

    async fn decide(&self, request: Request) -> Reply {
        match request {
            Request::Credential(action, asked) => self.credential(action, &asked).await,
            Request::Prompt(prompt) => self.prompt(&prompt).await,
        }
    }

    /// The account's remote `git` speaks of, if it is one.
    fn owned(&self, asked: &Asked) -> Option<(AccountId, RemoteAddress)> {
        let account = self.account.as_ref()?;
        rule::owned(account, asked).map(|remote| (account.clone(), remote))
    }

    async fn credential(&self, action: Action, asked: &Asked) -> Reply {
        // `git` then asks the user's own helpers. What it tells about their sign-ins is not ours to hear.
        let Some((account, remote)) = self.owned(asked) else { return Reply::No };
        match action {
            Action::Get => {
                if self.memory().refused >= REFUSALS {
                    return Reply::No;
                }
                let reply = self.ask(About::SignIn { account, remote }).await;
                if matches!(reply, Reply::SignIn { .. }) {
                    self.memory().gave = true;
                }
                reply
            }
            Action::Store => {
                let was_ours = {
                    let mut memory = self.memory();
                    if memory.gave {
                        memory.refused = 0;
                    }
                    memory.gave
                };
                if was_ours {
                    self.tell(Event::Accepted(account)).await;
                }
                Reply::Yes
            }
            Action::Erase => {
                let was_ours = {
                    let mut memory = self.memory();
                    if memory.gave {
                        memory.refused += 1;
                    }
                    std::mem::take(&mut memory.gave)
                };
                if was_ours {
                    self.tell(Event::Refused(account)).await;
                }
                Reply::Yes
            }
        }
    }

    async fn prompt(&self, asked: &Prompt) -> Reply {
        let text = String::from_utf8_lossy(&asked.text);
        let is_text = std::str::from_utf8(&asked.text).is_ok();
        let is_certain = self.ssh.names_the_server();
        let other = || About::Other { text: shown(&text), warning: (!is_certain).then_some(NOBODY_SAYS_WHO) };
        let about = match prompt::read(&text, asked.hint.as_deref()) {
            // The account's own server is asked about by `get`; when that brought nothing, nobody types a token here. For any other server the
            // user's own program is asked.
            Read::Remote(remote) => return if is_certain && self.owned(&remote).is_none() { Reply::Own } else { Reply::No },
            Read::HostAgain => return Reply::No,
            Read::AddressDiffers { host, address } => {
                let is_of_a_remote = self.names(&host);
                self.tell(Event::HostKeyDiffers { host, address, is_of_a_remote }).await;
                return Reply::No;
            }
            Read::Host(host) => About::UnknownHost(UnknownHost { is_of_a_remote: self.names(&host.host), ..host }),
            Read::Passphrase(_) | Read::Password { .. } | Read::Pin { .. } if !is_certain => other(),
            Read::Passphrase(None) => About::Passphrase { key: None, name: String::new(), again: self.is_again(asked, &text) },
            Read::Passphrase(Some((path, is_whole))) => {
                let file = Some(door::path(&path)).filter(|file| is_text && is_whole && file.is_absolute());
                let key = match file {
                    // If the look fails there is no fingerprint, and nothing is remembered.
                    Some(file) => spawn_blocking(move || key_file::look(file)).await.ok(),
                    None => None,
                };
                About::Passphrase { key, name: shown(&path), again: self.is_again(asked, &text) }
            }
            Read::Password { user, host } => {
                let is_of_a_remote = self.names(&host);
                About::Password { user, host, is_of_a_remote, again: self.is_again(asked, &text) }
            }
            Read::Pin { kind, key } => About::Pin { kind, name: key.as_deref().map(shown) },
            Read::Touch { kind, fingerprint } => About::Touch { kind, fingerprint },
            Read::Confirm => About::Confirm { text: shown(&text) },
            Read::Notice => About::Notice { text: shown(&text) },
            Read::Other => other(),
        };
        self.ask(about).await
    }

    /// Whether the same program asked the same before: then the answer was wrong. Another `ssh` of the same run asks for the first time. Where it is not
    /// known who asks, every repetition in the run counts, so that a wrong answer that is remembered is never given twice.
    fn is_again(&self, asked: &Prompt, text: &str) -> bool {
        !self.memory().asked.insert((asked.asker, text.to_owned()))
    }

    /// Whether a remote that is reached with SSH is at this host.
    fn names(&self, host: &str) -> bool {
        self.remotes.iter().filter(|remote| remote.transport() == Transport::Ssh).any(|remote| {
            let named = remote.host().unwrap_or_default().trim_start_matches('[').trim_end_matches(']');
            named.eq_ignore_ascii_case(host)
        })
    }

    async fn ask(&self, about: About) -> Reply {
        let (reply, answer) = oneshot::channel();
        let gone = CancellationToken::new();
        // Also when this future is dropped because the program or the run has ended.
        let _gone = gone.clone().drop_guard();
        self.tell(Event::Asked(Question { about, reply, gone })).await;
        answer.await.unwrap_or(Reply::No)
    }

    async fn tell(&self, event: Event) {
        // Without anybody to hear it the question is dropped here, which says no.
        let _ = self.events.send(event).await;
    }
}

/// 128 bits that nobody can guess, as text.
fn random() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

/// Compares without stopping at the first difference, so that the time taken doesn't tell how much of a guess was right.
fn same(a: &str, b: &str) -> bool {
    a.len() == b.len() && a.bytes().zip(b.bytes()).fold(0_u8, |difference, (a, b)| difference | (a ^ b)) == 0
}

#[cfg(test)]
#[path = "desk/tests.rs"]
mod tests;
