//! One run of a program: its input, its output with limits, and its end, which is always awaited.

#[cfg(unix)]
#[path = "process/unix.rs"]
pub(crate) mod system;
#[cfg(windows)]
#[path = "process/windows.rs"]
pub(crate) mod system;

use std::{
    collections::VecDeque,
    ffi::OsString,
    fs::File,
    io,
    path::PathBuf,
    pin::pin,
    process::{ExitStatus, Stdio},
    time::Duration,
};

use asya_for_git_model::Progress;
use process_wrap::tokio::ChildWrapper;
use tokio::{
    io::{AsyncRead, AsyncReadExt as _, AsyncWriteExt as _},
    process::{ChildStdin, Command},
    sync::mpsc::UnboundedSender,
    time::{sleep, timeout},
};
use tokio_util::sync::CancellationToken;

use super::{
    host::{Far, Host},
    live::Live,
    progress,
};

/// How long git may take to tidy up after it was asked to end.
const PATIENCE: Duration = Duration::from_secs(5);
/// How long the rest may take after git itself has ended: another git that did a part of it has lock files of its own.
const REST: Duration = Duration::from_secs(2);
/// How often is looked whether the rest has gone.
const LOOK: Duration = Duration::from_millis(10);
/// How long a run at the host may go on without the one who started it before that is told.
const SILENCE: Duration = Duration::from_secs(3);
/// Something git left running (a hook's child) can hold the pipes open. All that git itself wrote stands in them when it ended, so after this
/// long without a byte there is no more to come.
const QUIET: Duration = Duration::from_millis(500);
/// Something git left running can also write for ever. It is not listened to longer than this.
const LINGER: Duration = Duration::from_secs(5);
/// How much of the error output is kept from its start and from its end.
const KEPT_START: usize = 64 * 1024;
const KEPT_END: usize = 192 * 1024;
/// A longer line of the error output is no progress and is not held together.
const LINE_MAX: usize = 16 * 1024;

/// What to start.
pub(crate) struct Launch {
    pub(crate) program: PathBuf,
    pub(crate) arguments: Vec<OsString>,
    /// Changes to our own environment: a value, or none to take the variable out.
    pub(crate) environment: Vec<(OsString, Option<OsString>)>,
    pub(crate) folder: Option<PathBuf>,
    pub(crate) input: Vec<u8>,
    pub(crate) limit: usize,
    /// Where its answer goes instead of to us. The limit does not count then.
    pub(crate) into: Option<File>,
    pub(crate) progress: Option<UnboundedSender<Progress>>,
    /// Hears the lines of the error output that are no progress.
    pub(crate) live: Option<Live>,
    pub(crate) cancel: CancellationToken,
    /// None: it runs here.
    pub(crate) host: Option<Host>,
}

/// Why it ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum End {
    /// By itself.
    Own,
    /// We stopped it as it wrote more than the limit.
    Full,
    /// We stopped it as somebody asked for that.
    Cancelled,
}

/// What it said.
#[derive(Debug)]
pub(crate) struct Output {
    /// None if a signal ended it.
    pub(crate) code: Option<i32>,
    pub(crate) end: End,
    /// Never more than the limit.
    pub(crate) stdout: Vec<u8>,
    /// Without the lines about progress; the middle is left out if it is very long.
    pub(crate) stderr: Vec<u8>,
}

/// Why there is no output.
#[derive(Debug)]
pub(crate) enum LaunchError {
    /// It could not be started.
    Start(io::Error),
    /// It ran, but talking to it failed.
    Talk(io::Error),
}

/// Runs a program to its end. If this future is dropped, the program is stopped as if it was cancelled, and its end is awaited in the background.
pub(crate) async fn launch(mut launch: Launch) -> Result<Output, LaunchError> {
    if launch.cancel.is_cancelled() {
        return Ok(Output { code: None, end: End::Cancelled, stdout: Vec::new(), stderr: Vec::new() });
    }
    let (mut command, far) = match &launch.host {
        None => (here(&launch), None),
        Some(host) => host.command(&launch).map(|(command, far)| (command, Some(far))).map_err(LaunchError::Start)?,
    };
    command.stdout(launch.into.take().map_or_else(Stdio::piped, Stdio::from)).stderr(Stdio::piped());
    command.stdin(if launch.input.is_empty() { Stdio::null() } else { Stdio::piped() });
    let child = system::prepare(command).spawn().map_err(LaunchError::Start)?;
    let stop = launch.cancel.child_token();
    let _dropped = stop.clone().drop_guard();
    // A task of its own, as it has to outlive this future.
    let attending = tokio::spawn(attend(
        Leash { group: child.id(), child, far, ended: false },
        launch.input,
        launch.limit,
        (launch.progress, launch.live),
        stop,
    ));
    attending.await.map_err(|error| LaunchError::Talk(io::Error::other(error)))?
}

fn here(launch: &Launch) -> Command {
    let mut command = Command::new(&launch.program);
    command.args(&launch.arguments);
    for (name, value) in &launch.environment {
        match value {
            Some(value) => command.env(name, value),
            None => command.env_remove(name),
        };
    }
    if let Some(folder) = &launch.folder {
        command.current_dir(folder);
    }
    command
}

/// Holds a program while it runs. If the app ends, nobody is left to wait for it, so it is asked to end with all it started; where it can't be asked, it is
/// ended.
struct Leash {
    child: Box<dyn ChildWrapper>,
    /// The number of git and of the group of all it started. The child forgets it when git has ended.
    group: Option<u32>,
    /// The run itself, if it is at the host: `child` is only who started it there.
    far: Option<Far>,
    ended: bool,
}

impl Leash {
    /// The end of git itself. What it leaves running on purpose, such as its own watcher of files, is not waited for.
    async fn over(&mut self) -> io::Result<ExitStatus> {
        let status = self.child.inner_mut().wait().await?;
        if let Some(far) = &mut self.far {
            // Who started it can go before it does. It may still be writing then, so nobody goes on before it has ended, however long that takes.
            if let Ok(ended) = timeout(SILENCE, far.ended()).await {
                ended?;
            } else {
                far.is_silent();
                far.ended().await?;
            }
        }
        Ok(status)
    }

    /// Asks it and all it started to end. Gives whether waiting for that makes sense.
    fn ask_to_end(&self) -> bool {
        match &self.far {
            Some(far) => far.ask_to_end(self.child.as_ref()),
            None => system::ask_to_end(self.child.as_ref()),
        }
    }

    async fn stopped(&mut self) -> io::Result<ExitStatus> {
        if self.ask_to_end()
            && let Ok(status) = timeout(PATIENCE, self.over()).await
        {
            self.end_rest().await;
            return status;
        }
        if self.far.is_some() {
            return self.stopped_far().await;
        }
        // It fails only if all of them are gone already, and then the wait below ends at once.
        let _ = self.child.start_kill();
        self.over().await
    }

    /// At the host nobody can be sure that a word arrives, so it is said again until the end is known.
    async fn stopped_far(&mut self) -> io::Result<ExitStatus> {
        if let Some(far) = self.far.as_mut().filter(|_| matches!(self.child.inner_mut().try_wait(), Ok(Some(_)))) {
            // Who could have handed on the polite wish is gone, so git has not heard it.
            far.ask_by_the_host().await;
            if let Ok(status) = timeout(PATIENCE, self.over()).await {
                return status;
            }
        }
        loop {
            let Some(far) = &mut self.far else { return self.over().await };
            if !far.end_hard().await {
                let _ = self.child.start_kill();
            }
            if let Ok(status) = timeout(PATIENCE, self.over()).await {
                return status;
            }
            if let Some(far) = &mut self.far {
                far.is_silent();
            }
        }
    }

    /// Git itself has ended after the wish. What it started has heard it too and may still be tidying up, and may also not listen. At the host the script around
    /// git does this.
    async fn end_rest(&mut self) {
        if self.far.is_some() {
            return;
        }
        if let Some(group) = self.group {
            let gone = async {
                while system::is_any_left(group) {
                    sleep(LOOK).await;
                }
            };
            if timeout(REST, gone).await.is_ok() {
                return;
            }
        }
        let _ = self.child.start_kill();
    }
}

impl Drop for Leash {
    fn drop(&mut self) {
        if !self.ended && !self.ask_to_end() {
            let _ = self.child.start_kill();
        }
    }
}

async fn attend(
    mut leash: Leash,
    input: Vec<u8>,
    limit: usize,
    (progress, live): (Option<UnboundedSender<Progress>>, Option<Live>),
    stop: CancellationToken,
) -> Result<Output, LaunchError> {
    let child = &mut leash.child;
    let (exited, full) = (CancellationToken::new(), CancellationToken::new());
    let feeding = child.stdin().take().map(|pipe| tokio::spawn(feed(pipe, input)));
    let stdout = tokio::spawn(answer(child.stdout().take(), limit, exited.clone(), full.clone()));
    let stderr = tokio::spawn(errors(child.stderr().take(), progress, live, exited.clone()));

    let mut end = End::Own;
    let status = tokio::select! {
        status = leash.over() => status,
        () = stop.cancelled() => {
            end = End::Cancelled;
            leash.stopped().await
        }
        () = full.cancelled() => {
            end = End::Full;
            leash.stopped().await
        }
    };
    exited.cancel();
    if let Some(feeding) = feeding {
        feeding.abort();
    }
    let mut heard = pin!(async move { (stdout.await, stderr.await) });
    let (stdout, stderr) = tokio::select! {
        heard = &mut heard => heard,
        // Git itself has ended; the wish is for what it left behind.
        () = stop.cancelled(), if end == End::Own => {
            leash.ask_to_end();
            leash.end_rest().await;
            heard.await
        }
    };
    let status = status.map_err(LaunchError::Talk)?;
    leash.ended = true;
    let (stdout, cut) = stdout.map_err(io::Error::other).flatten().map_err(LaunchError::Talk)?;
    let stderr = stderr.map_err(io::Error::other).flatten().map_err(LaunchError::Talk)?;
    let code = match leash.far.as_ref().map(|far| far.code(&stderr)) {
        None => status.code(),
        Some(Ok(code)) => code,
        Some(Err(_)) if end == End::Cancelled => None,
        Some(Err(error)) => return Err(LaunchError::Start(error)),
    };
    // It was done before the wish to stop reached it: what happened is told, not what was wished.
    if end == End::Cancelled && code == Some(0) {
        end = End::Own;
    }
    if cut && end == End::Own {
        end = End::Full;
    }
    Ok(Output { code, end, stdout, stderr })
}

async fn feed(mut pipe: ChildStdin, input: Vec<u8>) {
    // A program that ends without reading all of it breaks the pipe. Its exit code tells whether that was wrong.
    let _ = pipe.write_all(&input).await;
    let _ = pipe.shutdown().await;
}

async fn answer(
    pipe: Option<impl AsyncRead + Unpin>,
    limit: usize,
    exited: CancellationToken,
    full: CancellationToken,
) -> io::Result<(Vec<u8>, bool)> {
    let mut kept = Vec::new();
    let mut cut = false;
    listen(pipe, &exited, |bytes| {
        let room = limit - kept.len();
        kept.extend_from_slice(&bytes[..bytes.len().min(room)]);
        cut = bytes.len() > room;
        !cut
    })
    .await?;
    if cut {
        full.cancel();
    }
    Ok((kept, cut))
}

async fn errors(
    pipe: Option<impl AsyncRead + Unpin>,
    progress: Option<UnboundedSender<Progress>>,
    live: Option<Live>,
    exited: CancellationToken,
) -> io::Result<Vec<u8>> {
    let mut lines = Lines { line: Vec::new(), is_cut: false, after_return: false, kept: Kept::default(), progress, live };
    listen(pipe, &exited, |bytes| {
        lines.take(bytes);
        true
    })
    .await?;
    Ok(lines.finish())
}

/// Hands on what comes until the pipe ends, `take` has enough, or the program ended and nothing more comes or too much still does.
async fn listen(pipe: Option<impl AsyncRead + Unpin>, exited: &CancellationToken, mut take: impl FnMut(&[u8]) -> bool) -> io::Result<()> {
    let Some(mut pipe) = pipe else { return Ok(()) };
    let mut buffer = vec![0; 64 * 1024];
    let mut over = pin!(async {
        exited.cancelled().await;
        sleep(LINGER).await;
    });
    loop {
        let read = tokio::select! {
            biased;
            () = &mut over => return Ok(()),
            read = pipe.read(&mut buffer) => read?,
            () = async { exited.cancelled().await; sleep(QUIET).await } => return Ok(()),
        };
        if read == 0 || !take(&buffer[..read]) {
            return Ok(());
        }
    }
}

/// The error output in lines. Git writes its progress over and over in one line that ends with `\r`.
struct Lines {
    line: Vec<u8>,
    /// Its start is gone already, as it is longer than is held together.
    is_cut: bool,
    after_return: bool,
    kept: Kept,
    progress: Option<UnboundedSender<Progress>>,
    live: Option<Live>,
}

impl Lines {
    fn take(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            match byte {
                b'\n' if self.after_return && self.line.is_empty() => {}
                b'\n' | b'\r' => self.end_line(),
                _ => {
                    self.line.push(byte);
                    if self.line.len() >= LINE_MAX {
                        self.kept.push(&self.line);
                        self.line.clear();
                        self.is_cut = true;
                    }
                }
            }
            self.after_return = byte == b'\r';
        }
    }

    fn end_line(&mut self) {
        if let Some(step) = progress::parse(&self.line) {
            if let Some(progress) = &self.progress {
                // Nobody listens any more: git goes on all the same.
                let _ = progress.send(step);
            }
        } else {
            match &mut self.live {
                Some(live) if self.is_cut => live.leave_out(),
                Some(live) => live.tell(&self.line),
                None => {}
            }
            self.line.push(b'\n');
            self.kept.push(&self.line);
        }
        self.line.clear();
        self.is_cut = false;
    }

    fn finish(mut self) -> Vec<u8> {
        if !self.line.is_empty() {
            self.end_line();
        }
        self.kept.finish()
    }
}

/// The start and the end of a text without a limit.
#[derive(Default)]
struct Kept {
    start: Vec<u8>,
    end: VecDeque<u8>,
    left_out: bool,
}

impl Kept {
    fn push(&mut self, bytes: &[u8]) {
        let (first, rest) = bytes.split_at(bytes.len().min(KEPT_START - self.start.len()));
        self.start.extend_from_slice(first);
        self.end.extend(rest);
        if self.end.len() > KEPT_END {
            self.left_out = true;
            self.end.drain(..self.end.len() - KEPT_END);
        }
    }

    fn finish(mut self) -> Vec<u8> {
        if self.left_out {
            self.start.extend_from_slice(b"\n[...]\n");
        }
        self.start.extend(self.end);
        self.start
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use tokio::sync::mpsc;

    use super::*;

    fn lines(parts: &[&[u8]]) -> (Vec<u8>, Vec<Progress>, Vec<String>) {
        let (sender, mut receiver) = mpsc::unbounded_channel();
        let (live, mut heard) = mpsc::channel(100);
        let live = Some(Live::new(live, None));
        let mut lines = Lines { line: Vec::new(), is_cut: false, after_return: false, kept: Kept::default(), progress: Some(sender), live };
        for part in parts {
            lines.take(part);
        }
        let kept = lines.finish();
        let mut steps = Vec::new();
        while let Ok(step) = receiver.try_recv() {
            steps.push(step);
        }
        (kept, steps, std::iter::from_fn(|| heard.try_recv().ok()).collect())
    }

    #[test]
    fn progress_is_told_and_not_kept() {
        let (kept, steps, heard) =
            lines(&[b"Cloning\nReceiving objects:  50% (1", b"/2)\rReceiving objects: 100% (2/2), done.\nwarning: odd\r", b"\n\nlast"]);
        assert_eq!(kept, b"Cloning\nwarning: odd\n\nlast\n");
        assert_eq!(steps.iter().map(|step| step.count).collect::<Vec<_>>(), [Some((1, 2)), Some((2, 2))]);
        assert_eq!(heard, ["Cloning", "warning: odd", "", "last"]);
    }

    /// Of a line that is not held together a secret could be cut in two, and then nobody would know it.
    #[test]
    fn a_line_that_is_too_long_is_kept_and_not_handed_on() {
        let long = vec![b'x'; LINE_MAX + 5];
        let (kept, _, heard) = lines(&[b"before\n", &long, b"\nafter\n"]);
        assert_eq!(kept.len(), b"before\n".len() + long.len() + b"\nafter\n".len());
        assert_eq!(heard, ["before", "[1 line left out]", "after"]);
    }

    #[test]
    fn a_long_text_keeps_its_start_and_its_end() {
        let mut kept = Kept::default();
        kept.push(b"first");
        for _ in 0..40 {
            kept.push(&[b'x'; 10_000]);
        }
        kept.push(b"last");
        let text = kept.finish();
        assert!(text.starts_with(b"firstx") && text.ends_with(b"xlast"));
        assert_eq!(text.len(), KEPT_START + KEPT_END + b"\n[...]\n".len());
    }

    #[cfg(unix)]
    mod programs {
        use std::time::Instant;

        use super::*;

        fn shell(script: &str) -> Launch {
            Launch {
                program: "/bin/sh".into(),
                arguments: vec!["-c".into(), script.into()],
                environment: Vec::new(),
                folder: None,
                input: Vec::new(),
                limit: 1 << 20,
                into: None,
                progress: None,
                live: None,
                cancel: CancellationToken::new(),
                host: None,
            }
        }

        #[tokio::test]
        async fn both_outputs_and_the_code_are_kept() {
            let output = launch(shell("echo out; echo err >&2; exit 3")).await.unwrap();
            assert_eq!((output.code, output.end), (Some(3), End::Own));
            assert_eq!((output.stdout, output.stderr), (b"out\n".to_vec(), b"err\n".to_vec()));
        }

        #[tokio::test]
        async fn much_input_and_output_do_not_block_each_other() {
            let input = vec![b'a'; 700_000];
            let output = launch(Launch { input: input.clone(), ..shell("cat") }).await.unwrap();
            assert_eq!(output.stdout, input);
        }

        #[tokio::test]
        async fn input_that_nobody_reads_is_no_error() {
            let output = launch(Launch { input: vec![b'a'; 700_000], ..shell("exit 0") }).await.unwrap();
            assert_eq!(output.code, Some(0));
        }

        #[tokio::test]
        async fn an_answer_for_a_file_has_no_limit() {
            let mut file = tempfile::tempfile().unwrap();
            let into = Some(file.try_clone().unwrap());
            let input = vec![b'a'; 700_000];
            let output = launch(Launch { input: input.clone(), limit: 10, into, ..shell("cat; echo err >&2") }).await.unwrap();
            assert_eq!((output.code, output.end, output.stdout, output.stderr), (Some(0), End::Own, Vec::new(), b"err\n".to_vec()));
            let mut written = Vec::new();
            std::io::Seek::rewind(&mut file).unwrap();
            std::io::Read::read_to_end(&mut file, &mut written).unwrap();
            assert_eq!(written, input);
        }

        #[tokio::test]
        async fn too_much_output_is_cut_and_the_program_stopped() {
            let output = launch(Launch { limit: 10_000, ..shell("while :; do echo aaaaaaaaaaaaaaaa; done") }).await.unwrap();
            assert_eq!((output.end, output.stdout.len()), (End::Full, 10_000));
            let whole = launch(Launch { limit: 4, ..shell("echo abc") }).await.unwrap();
            assert_eq!((whole.end, whole.stdout), (End::Own, b"abc\n".to_vec()));
        }

        #[tokio::test]
        async fn the_polite_wish_lets_it_tidy_up() {
            let folder = tempfile::tempdir().unwrap();
            let lock = folder.path().join("lock");
            let script = format!("trap 'rm {0}; exit 1' TERM; touch {0}; while :; do sleep 0.05; done", lock.display());
            let cancel = CancellationToken::new();
            let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..shell(&script) }));
            until(|| lock.exists()).await;
            cancel.cancel();
            assert_eq!(running.await.unwrap().unwrap().end, End::Cancelled);
            assert!(!lock.exists());
        }

        #[tokio::test]
        async fn one_that_does_not_listen_is_ended_hard() {
            let folder = tempfile::tempdir().unwrap();
            let ready = folder.path().join("ready");
            let script = format!("trap '' TERM; touch {}; while :; do sleep 0.05; done", ready.display());
            let cancel = CancellationToken::new();
            let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..shell(&script) }));
            until(|| ready.exists()).await;
            let start = Instant::now();
            cancel.cancel();
            let output = running.await.unwrap().unwrap();
            assert_eq!((output.end, output.code), (End::Cancelled, None));
            assert!(start.elapsed() >= PATIENCE);
        }

        #[tokio::test]
        async fn a_dropped_one_is_stopped_with_its_children() {
            let folder = tempfile::tempdir().unwrap();
            let (ready, ended) = (folder.path().join("ready"), folder.path().join("ended"));
            let script =
                // Git waits for what it started as well. Whatever is left when the first one has ended is ended at once.
                format!("trap : TERM; (trap 'touch {1}; exit' TERM; touch {0}; while :; do sleep 0.05; done) & wait; wait", ready.display(), ended.display());
            let running = tokio::spawn(launch(shell(&script)));
            until(|| ready.exists()).await;
            running.abort();
            until(|| ended.exists()).await;
        }

        #[tokio::test]
        async fn what_was_left_running_is_not_waited_for() {
            let start = Instant::now();
            let output = launch(shell("sleep 20 & echo done")).await.unwrap();
            assert_eq!(output.stdout, b"done\n");
            assert!(start.elapsed() < Duration::from_secs(10));
        }

        #[tokio::test]
        async fn what_was_left_writing_is_not_heard_for_ever() {
            let start = Instant::now();
            let output = launch(shell("(while :; do echo more; sleep 0.05; done) & echo done")).await.unwrap();
            assert_eq!((output.code, output.end), (Some(0), End::Own));
            assert!(output.stdout.windows(5).any(|line| line == b"done\n"));
            assert!(start.elapsed() < LINGER + Duration::from_secs(5));
        }

        #[tokio::test]
        async fn a_wish_is_heard_after_the_program_itself_ended() {
            let folder = tempfile::tempdir().unwrap();
            let ready = folder.path().join("ready");
            let script = format!("(touch {}; while :; do echo more; sleep 0.05; done) & exit 0", ready.display());
            let cancel = CancellationToken::new();
            let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..shell(&script) }));
            until(|| ready.exists()).await;
            let start = Instant::now();
            cancel.cancel();
            running.await.unwrap().unwrap();
            assert!(start.elapsed() < LINGER);
        }

        /// Git lets another git do a part of a stash or a merge, and that one has a lock file of its own. It goes a little later than the first.
        #[tokio::test]
        async fn a_child_has_time_to_tidy_up_too() {
            let folder = tempfile::tempdir().unwrap();
            let lock = folder.path().join("lock");
            let script = format!(
                "(trap 'sleep 0.3; rm {0}; exit 1' TERM; touch {0}; while :; do sleep 0.05; done) & trap 'exit 1' TERM; while :; do sleep 0.05; done",
                lock.display()
            );
            let cancel = CancellationToken::new();
            let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..shell(&script) }));
            until(|| lock.exists()).await;
            cancel.cancel();
            assert_eq!(running.await.unwrap().unwrap().end, End::Cancelled);
            assert!(!lock.exists());
        }

        /// The program itself goes at the polite wish, its child does not listen.
        #[tokio::test]
        async fn a_child_that_does_not_listen_is_ended_too() {
            let folder = tempfile::tempdir().unwrap();
            let alive = folder.path().join("alive");
            let script = format!(
                "(trap '' TERM; while :; do touch {}; sleep 0.05; done) & trap 'exit 1' TERM; while :; do sleep 0.05; done",
                alive.display()
            );
            let cancel = CancellationToken::new();
            let running = tokio::spawn(launch(Launch { cancel: cancel.clone(), ..shell(&script) }));
            until(|| alive.exists()).await;
            cancel.cancel();
            assert_eq!(running.await.unwrap().unwrap().end, End::Cancelled);
            sleep(Duration::from_millis(200)).await;
            std::fs::remove_file(&alive).unwrap();
            sleep(Duration::from_millis(500)).await;
            assert!(!alive.exists());
        }

        /// The app ends: its runtime goes, and with it whoever waits.
        #[test]
        fn nothing_goes_on_without_the_app() {
            let folder = tempfile::tempdir().unwrap();
            let alive = folder.path().join("alive");
            // A question that waits for its answer, somewhere below git.
            let script = format!("(while :; do touch {}; sleep 0.05; done) & wait", alive.display());
            let app = tokio::runtime::Builder::new_multi_thread().enable_all().build().unwrap();
            app.block_on(async {
                tokio::spawn(launch(shell(&script)));
                until(|| alive.exists()).await;
            });
            drop(app);
            std::thread::sleep(Duration::from_millis(300));
            std::fs::remove_file(&alive).unwrap();
            std::thread::sleep(Duration::from_millis(500));
            assert!(!alive.exists());
        }

        #[tokio::test]
        async fn one_that_was_done_already_is_not_called_cancelled() {
            let cancel = CancellationToken::new();
            let output = launch(Launch { cancel: cancel.clone(), ..shell("exit 0") }).await.unwrap();
            cancel.cancel();
            assert_eq!(output.end, End::Own);
            let before = launch(Launch { cancel, ..shell("exit 0") }).await.unwrap();
            assert_eq!((before.end, before.code), (End::Cancelled, None));
        }

        #[tokio::test]
        async fn a_missing_program_is_an_error() {
            let missing = Launch { program: "/nowhere/git".into(), ..shell("") };
            assert!(matches!(launch(missing).await, Err(LaunchError::Start(error)) if error.kind() == io::ErrorKind::NotFound));
        }

        async fn until(mut done: impl FnMut() -> bool) {
            timeout(Duration::from_secs(20), async {
                while !done() {
                    sleep(Duration::from_millis(10)).await;
                }
            })
            .await
            .unwrap();
        }
    }

    proptest! {
        #[test]
        fn where_the_pieces_part_changes_nothing(bytes in proptest::collection::vec(prop_oneof![Just(b'\r'), Just(b'\n'), any::<u8>()], 0..200), at in 0_usize..200) {
            let (first, second) = bytes.split_at(at.min(bytes.len()));
            prop_assert_eq!(lines(&[first, second]), lines(&[&bytes]));
        }
    }
}
