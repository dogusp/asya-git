//! From `main` to the window, and from the window to the end.
//!
//! What has to be known before the window is asked for before Qt runs, on this thread; nothing waits on it afterwards.

use std::{
    ffi::{OsStr, OsString},
    io::{self, Write as _},
    path::PathBuf,
    process::ExitCode,
    time::Duration,
};

use asya_for_git_store::{Notice, Opened, Store};
use asya_for_git_system::{
    appearance::{self, Following},
    folders::Folders,
    notify::Notifier,
    single::{self, BadRequest, Instance, Request, SingleError, Start},
};
use tokio::{runtime::Runtime, sync::oneshot};

use crate::{
    arrivals,
    bridge::start as qt,
    desk, ending, environment, log,
    notices::{self, Banner, Kind},
    open, telling,
};

/// How often it is looked whether a file that was held came free. The store itself tries once a minute.
const LOOK_AGAIN: Duration = Duration::from_secs(30);

/// Why there is no window but the one that says so.
#[derive(Debug, thiserror::Error)]
enum StartError {
    #[error("{0}")]
    NoHome(#[from] asya_for_git_system::folders::NoHome),
    #[error("its folders can't be made: {0}")]
    Folders(io::Error),
    #[error("{0}")]
    Single(#[from] SingleError),
    #[error("{0}")]
    Store(#[from] asya_for_git_store::OpenError),
    #[error("the system gives it no threads: {0}")]
    Runtime(io::Error),
    #[error("the system lets it make no secure connection: {0}")]
    Connections(String),
    #[error("{0}")]
    Qt(#[from] qt::QtError),
}

impl StartError {
    /// What to do about it.
    const fn advice(&self) -> &'static str {
        match self {
            Self::NoHome(_) => "Sign in to your computer as a user with a home folder.",
            Self::Folders(_) => "Look whether the disk is full, and whether you may write in your home folder.",
            Self::Single(SingleError::NotAnswering) => "Close the one that is running, or sign out and in again.",
            Self::Single(SingleError::Other(_)) => "Look whether you may write in your home folder.",
            Self::Connections(_) => "Look whether the certificates of your system are installed.",
            Self::Qt(_) => "Install it again: a part of it may be missing. Your repositories and settings stay as they are.",
            Self::Store(_) | Self::Runtime(_) => "Close other programs, or start your computer again.",
        }
    }
}

/// What is ready before the window.
struct Ready {
    instance: Instance,
    opened: Opened,
    following: Following,
}

/// Runs the app and gives what the program ends with.
pub fn run() -> ExitCode {
    let mut words = std::env::args_os();
    let program = words.next().unwrap_or_default();
    let words: Vec<_> = words.collect();
    if let Some(version) = version(&words) {
        // Whoever closed the output wants no answer.
        let _ = writeln!(io::stdout(), "{version}");
        return ExitCode::SUCCESS;
    }
    // Before anything is started that could ask there.
    let without_terminal = asya_for_git_system::tty::leave();
    // As long as there is only this thread.
    environment::keep_from_qt(qt::set_variable);
    // Before the folder is left that a path on the command line is meant from.
    let request = asked(words.into_iter());
    leave_for_home();

    let folders = Folders::of_this_user();
    let made = folders.as_ref().map_or(Ok(()), Folders::create);
    if let Err(error) = log::start(folders.as_ref().ok().map(|folders| folders.logs.as_path())) {
        tracing::warn!(kind = ?error.kind(), "there is no log on the disk");
    }
    tracing::info!(version = env!("CARGO_PKG_VERSION"), system = std::env::consts::OS, "started");
    if let Err(error) = without_terminal {
        tracing::warn!(kind = ?error.kind(), "the terminal stays ours");
    }

    let runtime = match tokio::runtime::Builder::new_multi_thread().thread_name("asya-for-git").enable_all().build() {
        Ok(runtime) => runtime,
        Err(error) => return refuse(&program, &StartError::Runtime(error)),
    };
    let ready = match (folders, made) {
        (Ok(folders), Ok(())) => runtime.block_on(prepare(&folders, request.as_ref().unwrap_or(&Request::Show))),
        (Ok(_), Err(error)) => Err(StartError::Folders(error)),
        (Err(error), _) => Err(error.into()),
    };
    match ready {
        Ok(Some(ready)) => {
            let (code, instance) = show(&program, &runtime, ready, request);
            end(runtime);
            // Until the very end of this program, when the system also gives the files of the store free: the next start waits until then.
            std::mem::forget(instance);
            code
        }
        Ok(None) => {
            tracing::info!("handed over to the one that runs");
            handed_over(request.err())
        }
        Err(error) => refuse(&program, &error),
    }
}

/// The answer to `--version`, for scripts and packages. Nothing else runs then.
fn version(words: &[OsString]) -> Option<String> {
    matches!(words, [word] if word == "--version").then(|| format!("Asya for Git {}", env!("CARGO_PKG_VERSION")))
}

/// The one that runs came to the front, but what it was to open was nothing: whoever typed it has to hear of it here.
fn handed_over(error: Option<BadRequest>) -> ExitCode {
    let Some(error) = error else { return ExitCode::SUCCESS };
    eprintln!("{}", arrivals::sentence(error));
    ExitCode::FAILURE
}

fn asked(words: impl Iterator<Item = OsString>) -> Result<Request, BadRequest> {
    let current = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("/"));
    let mut words = words.peekable();
    // Qt's own words from a session manager or Finder (`-psn_0_1234`) mean nothing to us.
    while words.next_if(|word| word.as_encoded_bytes().starts_with(b"-psn_")).is_some() {}
    Request::from_arguments(words, &current)
}

/// A repository could hold a file that a program takes for its own when it is started there (docs/ARCHITECTURE.md §11), and a folder that is
/// somebody's current one can't be removed on Windows.
fn leave_for_home() {
    if let Some(home) = std::env::home_dir() {
        // It may not be there; then the folder stays as it was.
        let _ = std::env::set_current_dir(home);
    }
}

/// None if another one runs and has the request.
async fn prepare(folders: &Folders, request: &Request) -> Result<Option<Ready>, StartError> {
    let token = ["XDG_ACTIVATION_TOKEN", "DESKTOP_STARTUP_ID"].iter().find_map(|name| std::env::var(name).ok());
    let instance = match single::claim(&folders.state, request, token.as_deref()).await? {
        Start::First(instance) => instance,
        Start::HandedOver => return Ok(None),
    };
    // Only the first may read them: the second would see files that are being written.
    let opened = Store::open(&folders.config, &folders.state)?;
    Ok(Some(Ready { instance, opened, following: appearance::follow().await }))
}

/// Shows the window until it is closed. The instance comes back: it still is the first, but takes nothing more.
fn show(program: &OsStr, runtime: &Runtime, ready: Ready, request: Result<Request, BadRequest>) -> (ExitCode, Option<Instance>) {
    let Ready { instance, opened: Opened { store, notices }, following } = ready;
    desk::open(store, runtime.handle().clone(), following.now());
    // Before the first git.
    environment::look_for_programs(runtime.handle());
    if let Err(failure) = open::begin() {
        // Its own sentence ends with a full stop.
        let reason = if failure.details.is_empty() { failure.to_string() } else { failure.details };
        return (refuse(program, &StartError::Connections(reason.trim_end_matches('.').to_owned())), Some(instance));
    }
    let (held, others): (Vec<_>, Vec<_>) = notices.iter().partition(|notice| may_come_free(notice));
    for (notices, about) in [(others, None), (held, Some("held"))] {
        if !notices.is_empty() {
            let text: Vec<_> = notices.iter().map(ToString::to_string).collect();
            let banner = Banner::new(Kind::Warning, text.join(" "));
            notices::show(match about {
                Some(about) => banner.about(about),
                None => banner,
            });
        }
    }
    match request {
        Ok(request) => arrivals::take(request),
        Err(error) => arrivals::refuse(error),
    }
    let (closed, is_closed) = oneshot::channel();
    let arriving = runtime.spawn(arrivals::follow(instance, is_closed));
    runtime.spawn(follow_the_desktop(following));
    runtime.spawn(follow_the_disk());
    // Before Qt's loop: a Mac tells a click that started the app only to who listens by then.
    let (notifier, clicks) = runtime.block_on(Notifier::open());
    runtime.spawn(telling::follow(notifier, clicks));
    runtime.spawn(telling::look_for_versions());
    // Windows closes the windows of a session itself.
    #[cfg(unix)]
    runtime.spawn(follow_signals());
    #[cfg(target_os = "linux")]
    runtime.spawn(crate::window::desktop::follow());

    let shown = qt::show(program, qt::MAIN);
    // At once: a start from now on is no more for this window.
    let _ = closed.send(());
    let instance = runtime.block_on(arriving).ok();
    let code = match shown {
        Ok(()) => ExitCode::SUCCESS,
        // It was shown and ended.
        Err(error @ qt::QtError::Exit(_)) => {
            tracing::error!(%error, "the window ended");
            eprintln!("Asya for Git: {error}");
            ExitCode::FAILURE
        }
        Err(error) => refuse(program, &error.into()),
    };
    (code, instance)
}

async fn follow_the_desktop(mut following: Following) {
    while let Some(appearance) = following.changed().await {
        desk::system_look_changed(appearance);
    }
}

/// Whether a file that was found like this may be read later, and what is in it then takes the place of what we have.
const fn may_come_free(notice: &Notice) -> bool {
    matches!(notice, Notice::InUse(_) | Notice::Unreadable(..))
}

/// Says while something can't be written, and takes it back when it could. While a file is held it also looks whether the store read it
/// meanwhile, which it tells nobody.
async fn follow_the_disk() {
    let Some(store) = desk::store() else { return };
    let mut unsaved = store.unsaved();
    let mut is_held = store.is_held();
    loop {
        tokio::select! {
            changed = unsaved.changed() => {
                if changed.is_err() {
                    return;
                }
                let now = unsaved.borrow_and_update().clone();
                if now.is_nothing() {
                    notices::take_back("unsaved");
                } else {
                    notices::show(Banner::new(Kind::Warning, now.to_string()).about("unsaved"));
                }
            }
            () = tokio::time::sleep(LOOK_AGAIN), if is_held => {}
        }
        if is_held && !store.is_held() {
            is_held = false;
            notices::take_back("held");
            desk::read_again();
        }
    }
}

/// A session that ends, or `kill`, closes the window as the user does.
#[cfg(unix)]
async fn follow_signals() {
    use tokio::signal::unix::{SignalKind, signal};
    let (Ok(mut end), Ok(mut interrupt)) = (signal(SignalKind::terminate()), signal(SignalKind::interrupt())) else {
        tracing::warn!("signals can't be heard");
        return;
    };
    loop {
        tokio::select! {
            _ = end.recv() => {}
            _ = interrupt.recv() => {}
        }
        desk::quit();
    }
}

/// The window is gone.
fn end(runtime: Runtime) {
    runtime.block_on(ending::finish());
    // What still runs only reads.
    runtime.shutdown_timeout(ending::THREADS_LIMIT);
    tracing::info!("ended");
}

/// Shows why it can't start.
fn refuse(program: &OsStr, error: &StartError) -> ExitCode {
    tracing::error!(%error, "could not start");
    eprintln!("Asya for Git could not start: {error}");
    let text = format!("Asya for Git could not start, because {error}.\n\n{}", error.advice());
    qt::set_problem(text.clone());
    if let Err(error) = qt::show(program, qt::PROBLEM) {
        tracing::error!(%error, "not even the window that says so");
        eprintln!("Asya for Git: {error}");
        if !qt::tell_natively("Asya for Git", &text) {
            tracing::info!("this system has no message of its own");
        }
    }
    ExitCode::FAILURE
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_a_mac_adds_is_no_request() {
        assert_eq!(asked([OsString::from("-psn_0_1234")].into_iter()), Ok(Request::Show));
        assert_eq!(asked(["https://example.org/a.git".into()].into_iter()), Ok(Request::OpenAddress("https://example.org/a.git".into())));
        assert_eq!(asked(["--help".into()].into_iter()), Err(BadRequest::Arguments));
    }

    #[test]
    fn a_script_can_ask_for_the_version() {
        let words = |words: &[&str]| words.iter().map(OsString::from).collect::<Vec<_>>();
        assert_eq!(version(&words(&["--version"])), Some(format!("Asya for Git {}", env!("CARGO_PKG_VERSION"))));
        assert_eq!([version(&words(&[])), version(&words(&["--version", "a"])), version(&words(&["-v"]))], [None, None, None]);
    }

    #[test]
    fn a_bad_argument_is_a_failure_also_when_another_one_runs() {
        assert_eq!(format!("{:?}", handed_over(None)), format!("{:?}", ExitCode::SUCCESS));
        assert_eq!(format!("{:?}", handed_over(Some(BadRequest::Arguments))), format!("{:?}", ExitCode::FAILURE));
    }

    #[test]
    fn only_a_file_that_is_held_may_come_free() {
        use asya_for_git_store::Document::{Settings, State};
        assert!(may_come_free(&Notice::InUse(State)) && may_come_free(&Notice::Unreadable(Settings, "Permission denied".into())));
        assert!(!may_come_free(&Notice::Newer(Settings)) && !may_come_free(&Notice::Missing(State)));
    }

    #[test]
    fn every_reason_makes_a_whole_sentence() {
        let io = || io::Error::from(io::ErrorKind::StorageFull);
        for error in [
            StartError::NoHome(asya_for_git_system::folders::NoHome),
            StartError::Folders(io()),
            StartError::Single(SingleError::NotAnswering),
            StartError::Single(SingleError::Other(io())),
            StartError::Runtime(io()),
            StartError::Connections("no certificates".into()),
            StartError::Qt(qt::QtError::Window),
        ] {
            assert!(error.advice().ends_with('.') && !error.to_string().ends_with('.'), "{error}");
        }
    }
}
