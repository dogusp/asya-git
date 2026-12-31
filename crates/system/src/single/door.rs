//! The way of Windows and macOS, and of a Linux without a session bus.
//!
//! Whoever has the lock on `running.lock` is the first; the system takes it back when a program ends, however it ends. The first then opens a door
//! with an address that nobody can guess and writes it, with a key, into `running.json`. Both files are in a folder of the user's own, so whoever
//! has the key is a program of the same user.

use std::{
    fs::{File, OpenOptions, TryLockError},
    io,
    path::Path,
    time::Duration,
};

use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncBufReadExt as _, AsyncRead, AsyncReadExt as _, AsyncWrite, AsyncWriteExt as _, BufReader},
    sync::mpsc,
    task::JoinHandle,
    time::{Instant, sleep, timeout},
};

use super::{Arrived, FOLDER_MAX, Instance, PAUSE, Place, QUEUE, Request, SingleError, Start, TRYING, token};

#[cfg(windows)]
#[path = "windows_front.rs"]
mod front;
#[cfg(unix)]
#[path = "unix.rs"]
mod here;
#[cfg(windows)]
#[path = "windows.rs"]
mod here;

const LOCK: &str = "running.lock";
const NOTE: &str = "running.json";
/// The longest message or note, in bytes.
const MESSAGE_MAX: u64 = 2 * FOLDER_MAX as u64;
/// How long one message may take.
const PATIENCE: Duration = Duration::from_secs(5);
const TAKEN: &[u8] = b"taken\n";

/// Where the first is reached.
#[derive(Serialize, Deserialize)]
struct Note {
    address: String,
    key: String,
    program: u32,
}

/// What a second start says.
#[derive(Serialize, Deserialize)]
struct Message {
    key: String,
    /// The folder or address; none to only come to the front.
    open: Option<String>,
    activation: Option<String>,
}

/// The first one's place.
#[derive(Debug)]
pub(super) struct Door {
    listener: JoinHandle<()>,
    /// Unlocked when it is closed.
    _lock: File,
}

impl Drop for Door {
    fn drop(&mut self) {
        self.listener.abort();
    }
}

pub(super) async fn claim(state: &Path, request: &Request, activation: Option<&str>) -> Result<Start, SingleError> {
    let path = state.join(LOCK);
    let mut lock = blocking(move || OpenOptions::new().create(true).truncate(false).write(true).open(path)).await?;
    let end = Instant::now() + TRYING;
    loop {
        let own = state.to_owned();
        lock = match blocking(move || try_first(&own, lock)).await? {
            First::Ours(instance) => return Ok(Start::First(instance)),
            First::Taken(lock) => lock,
        };
        // The note may still be missing, or be that of one before.
        match hand_over(state, request, activation).await {
            Ok(()) => return Ok(Start::HandedOver),
            Err(error) if Instant::now() >= end => {
                tracing::warn!(%error, "the first program did not take it");
                return Err(SingleError::NotAnswering);
            }
            Err(_) => sleep(PAUSE).await,
        }
    }
}

/// Whose the first place is.
enum First {
    Ours(Instance),
    /// Somebody else's; this is the file again.
    Taken(File),
}

fn try_first(state: &Path, lock: File) -> io::Result<First> {
    match lock.try_lock() {
        Ok(()) => open(state, lock).map(First::Ours),
        Err(TryLockError::WouldBlock) => Ok(First::Taken(lock)),
        Err(TryLockError::Error(error)) => Err(error),
    }
}

/// Runs `work`, which waits for the disk, on a thread that may wait. The runtime is known there, too.
async fn blocking<T: Send + 'static>(work: impl FnOnce() -> io::Result<T> + Send + 'static) -> io::Result<T> {
    tokio::task::spawn_blocking(work).await.map_err(io::Error::other)?
}

/// **This blocks.**
fn open(state: &Path, lock: File) -> io::Result<Instance> {
    let key = random()?;
    let door = here::Listener::open()?;
    let note = Note { address: door.address().to_owned(), key: key.clone(), program: std::process::id() };
    write_note(state, &note)?;
    let (sender, arrived) = mpsc::channel(QUEUE);
    let listener = tokio::spawn(listen(door, key, sender));
    Ok(Instance { arrived, _place: Place::Door(Door { listener, _lock: lock }) })
}

/// Written beside it and moved, so that nobody reads half of it.
fn write_note(state: &Path, note: &Note) -> io::Result<()> {
    let new = state.join(format!("{NOTE}.new"));
    match std::fs::remove_file(&new) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => return Err(error),
        _ => {}
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    serde_json::to_writer(options.open(&new)?, note)?;
    std::fs::rename(new, state.join(NOTE))
}

async fn listen(mut door: here::Listener, key: String, sender: mpsc::Sender<Arrived>) {
    loop {
        match door.next().await {
            // One after the other: each has only a moment.
            Ok(visitor) => match timeout(PATIENCE, receive(visitor, &key, &sender)).await {
                Ok(Ok(())) => {}
                Ok(Err(error)) => tracing::info!(%error, "what another program sent was not taken"),
                Err(_) => tracing::info!("another program began to send something and stopped"),
            },
            Err(error) => {
                tracing::warn!(%error, "another start can't be heard now");
                sleep(PATIENCE).await;
            }
        }
    }
}

async fn receive(mut visitor: impl AsyncRead + AsyncWrite + Unpin, key: &str, sender: &mpsc::Sender<Arrived>) -> io::Result<()> {
    let line = line(&mut visitor).await?;
    let message: Message = serde_json::from_slice(&line)?;
    if message.key != key {
        return Err(io::Error::new(io::ErrorKind::PermissionDenied, "it has not the key"));
    }
    let open = message.open;
    let request =
        blocking(move || Request::from_travelled(open.as_deref()).map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)));
    let request = request.await?;
    let arrived = Arrived { request, activation: token(message.activation.as_deref()) };
    sender.try_send(arrived).map_err(|_| io::Error::new(io::ErrorKind::ResourceBusy, "the window takes nothing"))?;
    visitor.write_all(TAKEN).await?;
    visitor.flush().await?;
    // On Windows a pipe that is closed too early takes the answer along, so the other side closes first.
    let _ = visitor.read(&mut [0]).await;
    Ok(())
}

async fn line(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Vec<u8>> {
    let mut line = Vec::new();
    BufReader::new(from.take(MESSAGE_MAX)).read_until(b'\n', &mut line).await?;
    if line.ends_with(b"\n") { Ok(line) } else { Err(io::ErrorKind::UnexpectedEof.into()) }
}

async fn hand_over(state: &Path, request: &Request, activation: Option<&str>) -> io::Result<()> {
    let path = state.join(NOTE);
    let note: Note = blocking(move || {
        let mut content = Vec::new();
        io::Read::read_to_end(&mut io::Read::take(File::open(path)?, MESSAGE_MAX), &mut content)?;
        Ok(serde_json::from_slice(&content)?)
    })
    .await?;
    let message = Message { key: note.key, open: request.to_address(), activation: token(activation) };
    let mut text = serde_json::to_vec(&message)?;
    text.push(b'\n');
    let deliver = async {
        let mut door = here::connect(&note.address).await?;
        // Only the program that the user just started may let another come to the front.
        #[cfg(windows)]
        front::allow(note.program);
        door.write_all(&text).await?;
        door.flush().await?;
        if line(&mut door).await? == TAKEN { Ok(()) } else { Err(io::ErrorKind::InvalidData.into()) }
    };
    timeout(PATIENCE, deliver).await?
}

/// 128 bits that nobody can guess, as text.
fn random() -> io::Result<String> {
    let mut bytes = [0; 16];
    getrandom::fill(&mut bytes).map_err(io::Error::other)?;
    Ok(format!("{:032x}", u128::from_ne_bytes(bytes)))
}

#[cfg(test)]
mod tests {
    use super::*;

    async fn first(state: &Path) -> Instance {
        match claim(state, &Request::Show, None).await.unwrap() {
            Start::First(first) => first,
            Start::HandedOver => panic!("nobody else is there"),
        }
    }

    fn note(state: &Path) -> Note {
        serde_json::from_slice(&std::fs::read(state.join(NOTE)).unwrap()).unwrap()
    }

    #[tokio::test]
    async fn the_second_hands_over_and_after_the_end_there_is_a_new_first() {
        let state = tempfile::tempdir().unwrap();
        let mut one = first(state.path()).await;
        let folder = Request::from_folder(&state.path().join("a b%")).unwrap();
        for (request, activation) in [(folder, Some("t")), (Request::Show, None)] {
            assert!(matches!(claim(state.path(), &request, activation).await.unwrap(), Start::HandedOver));
            assert_eq!(one.next().await, Some(Arrived { request, activation: activation.map(str::to_owned) }));
        }
        drop(one);
        // Its note is still there, and leads nowhere.
        let _two = first(state.path()).await;
    }

    #[tokio::test]
    async fn a_start_during_a_slow_end_is_the_first_afterwards() {
        let state = tempfile::tempdir().unwrap();
        let mut one = first(state.path()).await;
        one.stop_taking();
        assert_eq!(one.next().await, None);
        let place = state.path().to_owned();
        let next = tokio::spawn(async move { claim(&place, &Request::Show, None).await });
        sleep(10 * PAUSE).await;
        assert!(!next.is_finished(), "it waits, and gives its request to nobody");
        drop(one);
        assert!(matches!(next.await.unwrap().unwrap(), Start::First(_)));
    }

    #[tokio::test]
    async fn a_visitor_without_the_key_or_with_nonsense_changes_nothing() {
        let state = tempfile::tempdir().unwrap();
        let mut one = first(state.path()).await;
        let note = note(state.path());
        let good = serde_json::json!({ "key": note.key, "open": "http://example.org", "activation": null }).to_string();
        for text in [r#"{"key":"x","open":null,"activation":null}"#, "nonsense", "", &good] {
            let mut door = here::connect(&note.address).await.unwrap();
            // It may be closed before all is written.
            let _ = door.write_all(format!("{text}\n").as_bytes()).await;
            assert_ne!(line(&mut door).await.ok().as_deref(), Some(TAKEN), "{text}");
        }
        assert!(matches!(claim(state.path(), &Request::Show, None).await.unwrap(), Start::HandedOver));
        assert_eq!(one.next().await.unwrap().request, Request::Show);
    }

    #[tokio::test]
    async fn visitors_that_leave_at_once_close_the_door_for_nobody() {
        let state = tempfile::tempdir().unwrap();
        let mut one = first(state.path()).await;
        let address = note(state.path()).address;
        for _ in 0..3 {
            drop(here::connect(&address).await.unwrap());
            assert!(matches!(claim(state.path(), &Request::Show, None).await.unwrap(), Start::HandedOver));
            assert_eq!(one.next().await.unwrap().request, Request::Show);
        }
    }

    #[tokio::test]
    async fn a_message_without_an_end_is_not_read_for_ever() {
        let long = vec![b'x'; 100_000];
        assert!(line(&mut long.as_slice()).await.is_err());
        assert_eq!(line(&mut &b"a\nb"[..]).await.unwrap(), b"a\n");
    }

    #[cfg(unix)]
    #[tokio::test]
    async fn the_note_and_the_door_are_the_users_alone() {
        use std::os::unix::fs::PermissionsExt as _;
        let state = tempfile::tempdir().unwrap();
        let one = first(state.path()).await;
        let mode = |path: &Path| std::fs::metadata(path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&state.path().join(NOTE)), 0o600);
        let door = std::path::PathBuf::from(note(state.path()).address);
        assert_eq!(mode(door.parent().unwrap()), 0o700);
        drop(one);
    }
}
