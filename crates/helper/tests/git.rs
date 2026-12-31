//! The real `git`: who is asked for which server, and who hears of a sign-in afterwards.
//!
//! The user's configuration has a second helper, a script that writes down whatever it is told. That is what `git-credential-store` does too,
//! with a file in plain text.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use std::path::Path;

use asya_for_git_helper::Desk;
use common::{SSH, account, git, question, sign_in, start};

/// The user's configuration: the same helper for every server and once more for `git.example` and a folder of it.
fn config(folder: &Path) -> String {
    let heard = folder.join("heard").to_string_lossy().replace('\\', "/");
    // `git` hands it to a shell, also on Windows. The word after it (`get`, `store`) comes as `$1`.
    let script = format!(
        "!f() {{ echo \\\"$1\\\" >> '{heard}'; cat >> '{heard}'; test \\\"$1\\\" != get || printf 'username=own\\\\npassword=own-secret\\\\n'; }}; f"
    );
    format!(
        "[credential]\n\thelper = \"{script}\"\n[credential \"https://git.example\"]\n\thelper = \"{script}\"\n[credential \"https://git.example:8443/lab/deep\"]\n\thelper = \"{script}\"\n"
    )
}

fn heard(folder: &Path) -> String {
    std::fs::read_to_string(folder.join("heard")).unwrap_or_default()
}

#[tokio::test]
async fn for_the_accounts_server_ours_is_alone() {
    for (server, address) in [
        ("git.example", "https://git.example/a/b.git"),
        ("git.example", "https://somebody@git.example/a/b.git"),
        ("https://git.example:8443/lab", "https://git.example:8443/lab/deep/a.git"),
        ("git.example", "https://git.example./a/b.git"),
        ("my_host", "https://my_host/a/b.git"),
        ("my_host:8443", "https://my_host:8443/a/b.git"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let config = config(folder.path());
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(server)), Vec::new(), SSH).unwrap();
        let filling = start(git(folder.path(), &config, &run, &["credential", "fill"]), &format!("url={address}\n\n"));
        question(&mut run).await.answer(sign_in("our-t0k")).unwrap();
        let filled = filling.await.unwrap();
        assert!(filled.stdout.contains("password=our-t0k\n"), "{address}: {filled:?}");
        for verdict in ["approve", "reject"] {
            let said = start(git(folder.path(), &config, &run, &["credential", verdict]), &format!("{}\n", filled.stdout)).await.unwrap();
            assert_eq!(said.code, Some(0), "{said:?}");
            assert!(run.next().await.is_some());
        }
        assert_eq!(heard(folder.path()), "", "{address}");
    }
}

#[tokio::test]
async fn for_every_other_server_the_users_setup_is_untouched() {
    for (server, address) in [
        (Some("git.example"), "https://other.example/a/b.git"),
        (Some("git.example"), "http://git.example/a/b.git"),
        (Some("git.example"), "https://git.example:8443/a/b.git"),
        (Some("https://git.example:8443/lab"), "https://git.example:8443/laboratory/a.git"),
        (Some("my_host"), "https://my_host:8443/a/b.git"),
        (Some("my_host:8443"), "https://my_host/a/b.git"),
        (Some("my_host"), "http://my_host/a/b.git"),
        (Some("my_host"), "https://myxhost/a/b.git"),
        (Some("https://git.example:8443/lab"), "https://git.example:8443/lab/../other/a.git"),
        // A run without an account.
        (None, "https://git.example/a/b.git"),
    ] {
        let folder = tempfile::tempdir().unwrap();
        let config = config(folder.path());
        let desk = Desk::open().unwrap();
        let run = desk.run(server.map(account), Vec::new(), SSH).unwrap();
        let filled = start(git(folder.path(), &config, &run, &["credential", "fill"]), &format!("url={address}\n\n")).await.unwrap();
        assert!(filled.stdout.contains("password=own-secret\n"), "{address}: {filled:?}");
        // As without us: the helper is not told a path that the user did not ask for.
        let heard = heard(folder.path());
        assert!(heard.starts_with("get\n") && !heard.contains("path="), "{address}: {heard}");
    }
}

/// Over https, as nothing else is given a sign-in.
#[cfg(unix)]
mod server {
    use std::{
        path::PathBuf,
        sync::{Arc, Mutex},
    };

    use asya_for_git_helper::{ADDRESS, Event, KEY, Run};
    use base64::{Engine as _, engine::general_purpose::STANDARD};
    use tokio::{
        io::{AsyncBufReadExt as _, AsyncWriteExt as _, BufReader},
        net::{TcpListener, TcpStream},
        process::Command,
    };
    use tokio_rustls::{TlsAcceptor, rustls};

    use super::*;
    use crate::common::Said;

    /// `mara:our-t0k`
    const OURS: &str = "Basic bWFyYTpvdXItdDBr";
    const COMMIT: &str = "1234567890123456789012345678901234567890";

    /// What a server does.
    #[derive(Clone)]
    enum Way {
        /// It takes this sign-in and has a repository.
        Wants(&'static str),
        /// It sends on to another server at once.
        SendsOn(String),
        /// It sends on whoever is signed in.
        SendsOnAfter(&'static str, String),
    }

    /// A server on this computer.
    struct Server {
        /// `127.0.0.1:port`
        host: String,
        /// The sign-ins it was shown, one for each request.
        shown: Arc<Mutex<Vec<Option<String>>>>,
    }

    impl Server {
        fn shown(&self) -> Vec<Option<String>> {
            self.shown.lock().unwrap().clone()
        }
    }

    /// One certificate for all of them, and its file for `git`.
    struct Trust {
        acceptor: TlsAcceptor,
        file: PathBuf,
    }

    impl Trust {
        fn new(folder: &Path) -> Self {
            let own = rcgen::generate_simple_self_signed(["127.0.0.1".to_owned(), "git.example".to_owned()]).unwrap();
            let file = folder.join("certificate.pem");
            // `git` reads it as PEM: base64 in short lines.
            let text = STANDARD.encode(own.cert.der());
            let lines: Vec<_> = text.as_bytes().chunks(64).map(|line| std::str::from_utf8(line).unwrap()).collect();
            let pem = format!("-----BEGIN CERTIFICATE-----\n{}\n-----END CERTIFICATE-----\n", lines.join("\n"));
            std::fs::write(&file, pem).unwrap();
            let settings = rustls::ServerConfig::builder_with_provider(Arc::new(rustls::crypto::aws_lc_rs::default_provider()))
                .with_safe_default_protocol_versions()
                .unwrap()
                .with_no_client_auth()
                .with_single_cert(vec![own.cert.der().clone()], own.signing_key.into())
                .unwrap();
            Self { acceptor: TlsAcceptor::from(Arc::new(settings)), file }
        }

        async fn server(&self, way: Way) -> Server {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let host = listener.local_addr().unwrap().to_string();
            let shown = Arc::<Mutex<Vec<Option<String>>>>::default();
            let (acceptor, noted) = (self.acceptor.clone(), Arc::clone(&shown));
            tokio::spawn(async move {
                while let Ok((stream, _)) = listener.accept().await {
                    tokio::spawn(serve(acceptor.clone(), stream, way.clone(), Arc::clone(&noted)));
                }
            });
            Server { host, shown }
        }
    }

    /// One request, and then the connection is closed.
    async fn serve(acceptor: TlsAcceptor, stream: TcpStream, way: Way, shown: Arc<Mutex<Vec<Option<String>>>>) {
        let Ok(stream) = acceptor.accept(stream).await else { return };
        let mut stream = BufReader::new(stream);
        let mut lines = Vec::new();
        loop {
            let mut line = String::new();
            if stream.read_line(&mut line).await.unwrap_or(0) == 0 {
                return;
            }
            if line.trim_end().is_empty() {
                break;
            }
            lines.push(line.trim_end().to_owned());
        }
        let path = lines[0].split(' ').nth(1).unwrap().to_owned();
        let authorization = lines.iter().find_map(|line| {
            let (name, value) = line.split_once(": ")?;
            name.eq_ignore_ascii_case("authorization").then(|| value.to_owned())
        });
        shown.lock().unwrap().push(authorization.clone());
        let repository = || {
            let body = if path.ends_with("/HEAD") { "ref: refs/heads/main\n".to_owned() } else { format!("{COMMIT}\trefs/heads/main\n") };
            format!("HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len())
        };
        let sent_on =
            |host: &str| format!("HTTP/1.1 302 Found\r\nLocation: https://{host}{path}\r\nContent-Length: 0\r\nConnection: close\r\n\r\n");
        let refused =
            "HTTP/1.1 401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"x\"\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".to_owned();
        let answer = match &way {
            Way::Wants(wanted) if authorization.as_deref() == Some(*wanted) => repository(),
            Way::SendsOnAfter(wanted, host) if authorization.as_deref() == Some(*wanted) => sent_on(host),
            Way::SendsOn(host) => sent_on(host),
            Way::Wants(_) | Way::SendsOnAfter(..) => refused,
        };
        let _ = stream.write_all(answer.as_bytes()).await;
        let _ = stream.shutdown().await;
    }

    fn look(folder: &Path, config: &str, trust: &Trust, run: &Run, host: &str) -> tokio::task::JoinHandle<Said> {
        let mut command: Command = git(folder, config, run, &["ls-remote", &format!("https://{host}/a/b.git")]);
        command.env("GIT_SSL_CAINFO", &trust.file).env_remove("GIT_SSL_NO_VERIFY").env("NO_PROXY", "127.0.0.1");
        start(command, "")
    }

    #[tokio::test]
    async fn a_sign_in_that_is_right_is_kept_by_nobody_else() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        let server = trust.server(Way::Wants(OURS)).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let looking = look(folder.path(), &config, &trust, &run, &server.host);
        question(&mut run).await.answer(sign_in("our-t0k")).unwrap();
        let said = looking.await.unwrap();
        assert!(said.code == Some(0) && said.stdout.contains(COMMIT), "{said:?}");
        assert!(matches!(run.next().await, Some(Event::Accepted(_))));
        assert_eq!(heard(folder.path()), "");
        assert!(server.shown().contains(&Some(OURS.to_owned())));
    }

    #[tokio::test]
    async fn a_wrong_one_is_told_and_git_fails_cleanly() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        let server = trust.server(Way::Wants(OURS)).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let looking = look(folder.path(), &config, &trust, &run, &server.host);
        question(&mut run).await.answer(sign_in("stale-t0k")).unwrap();
        let said = looking.await.unwrap();
        assert!(said.code != Some(0) && said.stderr.contains("Authentication failed"), "{said:?}");
        assert!(!said.stderr.contains("stale-t0k"));
        assert!(matches!(run.next().await, Some(Event::Refused(_))));
        assert_eq!(heard(folder.path()), "");
    }

    #[tokio::test]
    async fn one_that_is_not_there_ends_git_without_any_other_question() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        let server = trust.server(Way::Wants(OURS)).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let looking = look(folder.path(), &config, &trust, &run, &server.host);
        question(&mut run).await.decline();
        let said = looking.await.unwrap();
        // `crates/git` knows these words as a sign-in that is missing.
        assert!(said.code != Some(0) && said.stderr.contains("could not read Username for "), "{said:?}");
        assert_eq!(heard(folder.path()), "");
    }

    /// Another port of the same computer is another server. The user's own helper is asked for it, as in the terminal, and never hears of our sign-in.
    #[tokio::test]
    async fn a_redirect_to_another_server_gets_nothing_of_ours() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        // `own:own-secret`
        let other = trust.server(Way::Wants("Basic b3duOm93bi1zZWNyZXQ=")).await;
        let server = trust.server(Way::SendsOn(other.host.clone())).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let mut looking = look(folder.path(), &config, &trust, &run, &server.host);
        let said = tokio::select! {
            said = &mut looking => said.unwrap(),
            event = run.next() => panic!("asked: {event:?}"),
        };
        assert!(said.code == Some(0) && said.stdout.contains(COMMIT), "{said:?}");
        let heard = heard(folder.path());
        assert!(heard.contains(&format!("host={}\n", other.host)) && heard.contains("store\n"), "{heard}");
        assert!(!heard.contains(&server.host), "{heard}");
    }

    #[tokio::test]
    async fn a_redirect_after_the_sign_in_does_not_take_it_along() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        let other = trust.server(Way::Wants("nothing")).await;
        let server = trust.server(Way::SendsOnAfter(OURS, other.host.clone())).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let looking = look(folder.path(), &config, &trust, &run, &server.host);
        question(&mut run).await.answer(sign_in("our-t0k")).unwrap();
        let said = looking.await.unwrap();
        assert_ne!(said.code, Some(0));
        assert!(server.shown().contains(&Some(OURS.to_owned())));
        let shown = other.shown();
        assert!(!shown.is_empty() && !shown.contains(&Some(OURS.to_owned())), "{shown:?}");
        assert!(!heard(folder.path()).contains("our-t0k"));
    }

    /// A repository can name a certificate authority of its own and say where a server is. The engine sees that and runs without the account: then
    /// a false server gets what it would get in the terminal, and nothing of ours.
    #[tokio::test]
    async fn a_false_server_named_by_the_repository_gets_nothing_of_ours() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        // `own:own-secret`
        let server = trust.server(Way::Wants("Basic b3duOm93bi1zZWNyZXQ=")).await;
        let port = server.host.rsplit(':').next().unwrap();
        let desk = Desk::open().unwrap();
        let mut run = desk.run(None, Vec::new(), SSH).unwrap();
        let resolve = format!("git.example:{port}:127.0.0.1");
        for arguments in [
            &["init", "-q", "repository"][..],
            &["-C", "repository", "config", "http.sslCAInfo", trust.file.to_str().unwrap()],
            &["-C", "repository", "config", "http.curloptResolve", &resolve],
        ] {
            let said = start(git(folder.path(), &config, &run, arguments), "").await.unwrap();
            assert_eq!(said.code, Some(0), "{said:?}");
        }
        let address = format!("https://git.example:{port}/a/b.git");
        let mut command = git(folder.path(), &config, &run, &["-C", "repository", "ls-remote", &address]);
        for name in ["GIT_SSL_CAINFO", "GIT_SSL_CAPATH", "GIT_SSL_NO_VERIFY"] {
            command.env_remove(name);
        }
        command.env("NO_PROXY", "git.example");
        let mut looking = start(command, "");
        let said = tokio::select! {
            said = &mut looking => said.unwrap(),
            event = run.next() => panic!("asked: {event:?}"),
        };
        // It did reach the false server, so the test shows something.
        assert!(said.code == Some(0) && said.stdout.contains(COMMIT), "{said:?}");
        assert!(!server.shown().contains(&Some(OURS.to_owned())));
    }

    #[tokio::test]
    async fn a_run_cancelled_while_a_question_is_open_leaves_nothing() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        let server = trust.server(Way::Wants(OURS)).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let looking = look(folder.path(), &config, &trust, &run, &server.host);
        let asked = question(&mut run).await;
        drop(run);
        let said = looking.await.unwrap();
        assert_ne!(said.code, Some(0));
        asked.gone().cancelled().await;
        // Too late: nobody gets it.
        assert_eq!(asked.answer(sign_in("our-t0k")), Ok(()));
        assert!(!server.shown().contains(&Some(OURS.to_owned())));
    }

    /// What a hook or an alias of the same run can see has no token in it.
    #[tokio::test]
    async fn the_token_is_in_no_environment_and_no_argument() {
        let folder = tempfile::tempdir().unwrap();
        let (config, trust) = (config(folder.path()), Trust::new(folder.path()));
        let server = trust.server(Way::Wants(OURS)).await;
        let desk = Desk::open().unwrap();
        let mut run = desk.run(Some(account(&server.host)), Vec::new(), SSH).unwrap();
        let command = {
            let trace = folder.path().join("trace");
            let mut command = git(folder.path(), &config, &run, &["ls-remote", &format!("https://{}/a/b.git", server.host)]);
            // `git` writes down every program it starts, with its arguments and the variables it sets.
            command
                .env("GIT_SSL_CAINFO", &trust.file)
                .env("NO_PROXY", "127.0.0.1")
                .env("GIT_TRACE", &trace)
                .env("GIT_TRACE2_EVENT", folder.path().join("trace2"));
            command
        };
        let environment: Vec<_> =
            command.as_std().get_envs().map(|(name, value)| (name.to_owned(), value.map(ToOwned::to_owned))).collect();
        assert!(environment.iter().any(|(name, _)| name == ADDRESS) && environment.iter().any(|(name, _)| name == KEY));
        assert!(!format!("{environment:?} {:?}", command.as_std().get_args()).contains("our-t0k"));
        let looking = start(command, "");
        question(&mut run).await.answer(sign_in("our-t0k")).unwrap();
        let said = looking.await.unwrap();
        assert!(said.stdout.contains(COMMIT), "{said:?}");
        for file in ["trace", "trace2"] {
            let trace = std::fs::read_to_string(folder.path().join(file)).unwrap();
            assert!(trace.contains("ls-remote") && !trace.contains("our-t0k"), "{trace}");
        }
        assert!(!said.stderr.contains("our-t0k"));
    }
}
