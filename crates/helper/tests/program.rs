//! The real program against the app's side of it.

#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

mod common;

use asya_for_git_helper::{ADDRESS, About, Answer, Desk, Event, KEY};
use common::{SOON, SSH, Said, account, helper, program, question, sign_in, start};
use tokio::{process::Command, time::timeout};

const GET: &str = "protocol=https\nhost=git.example\nwwwauth[]=Basic realm=\"x\"\n\n";

#[tokio::test]
async fn a_sign_in_goes_from_question_to_verdict() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    let asking = start(program(&run, "get"), GET);
    question(&mut run).await.answer(sign_in("t0k")).unwrap();
    let said = asking.await.unwrap();
    assert_eq!((said.code, said.stdout.as_str(), said.stderr.as_str()), (Some(0), "username=mara\npassword=t0k\n", ""));

    let verdict = "protocol=https\nhost=git.example\nusername=mara\npassword=t0k\n\n";
    let said = start(program(&run, "store"), verdict).await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(0), ""));
    assert!(matches!(run.next().await, Some(Event::Accepted(_))));
    start(program(&run, "erase"), verdict).await.unwrap();
    assert!(matches!(run.next().await, Some(Event::Refused(_))));
}

#[tokio::test]
async fn another_server_gets_nothing_and_nobody_is_asked() {
    let desk = Desk::open().unwrap();
    let run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    for host in ["evil.example", "git.example:8443", "git.example@evil.example", "git.example\r"] {
        let said = start(program(&run, "get"), &format!("protocol=https\nhost={host}\n\n")).await.unwrap();
        assert_eq!((said.code, said.stdout.as_str()), (Some(0), ""), "{host:?}");
    }
}

#[tokio::test]
async fn a_question_of_ssh_is_answered_on_one_line() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(None, Vec::new(), SSH).unwrap();
    let asking = start(program(&run, "git@git.example's password: "), "");
    let asked = question(&mut run).await;
    assert_eq!(asked.about, About::Password { user: "git".into(), host: "git.example".into(), is_of_a_remote: false, again: false });
    asked.answer(Answer::Text("ü b".into())).unwrap();
    let said = asking.await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(0), "ü b\n"));

    let asking = start(program(&run, "Something else? "), "");
    question(&mut run).await.decline();
    let said = asking.await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(1), ""));
}

#[tokio::test]
async fn yes_or_no_is_said_by_the_exit_code() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(None, Vec::new(), SSH).unwrap();
    for (yes, code) in [(true, 0), (false, 1)] {
        let mut command = program(&run, "Add key a (b) to agent?");
        command.env("SSH_ASKPASS_PROMPT", "confirm");
        let asking = start(command, "");
        let asked = question(&mut run).await;
        assert_eq!(asked.about, About::Confirm { text: "Add key a (b) to agent?".into() });
        if yes {
            asked.answer(Answer::Yes).unwrap();
        } else {
            asked.decline();
        }
        assert_eq!(asking.await.unwrap().code, Some(code));
    }
}

/// The variable can be left over from whoever started the app.
#[tokio::test]
async fn a_passphrase_is_no_yes_or_no() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(None, Vec::new(), SSH).unwrap();
    let mut command = program(&run, "Enter passphrase for key 'id': ");
    command.env("SSH_ASKPASS_PROMPT", "confirm");
    let asking = start(command, "");
    let asked = question(&mut run).await;
    assert!(matches!(asked.about, About::Passphrase { .. }), "{asked:?}");
    asked.answer(Answer::Text("made-up".into())).unwrap();
    assert_eq!(asking.await.unwrap().stdout, "made-up\n");
}

/// `ssh` ends the program when the key was touched.
#[tokio::test]
async fn a_touch_is_gone_when_the_program_is_ended() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(None, Vec::new(), SSH).unwrap();
    let mut command = program(&run, "Confirm user presence for key ED25519-SK SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU");
    command.env("SSH_ASKPASS_PROMPT", "none");
    let asking = start(command, "");
    let asked = question(&mut run).await;
    assert!(matches!(asked.about, About::Touch { .. }), "{asked:?}");
    asking.abort();
    timeout(SOON, asked.gone().cancelled()).await.unwrap();
}

#[tokio::test]
async fn a_run_that_is_cancelled_ends_the_program() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(None, Vec::new(), SSH).unwrap();
    let asking = start(program(&run, "Something else? "), "");
    let asked = question(&mut run).await;
    drop(run);
    assert_eq!(asking.await.unwrap().code, Some(1));
    timeout(SOON, asked.gone().cancelled()).await.unwrap();
}

/// Both are there before anybody looks.
#[tokio::test]
async fn an_answer_together_with_the_end_is_not_given() {
    let desk = Desk::open().unwrap();
    let mut run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    let asking = start(program(&run, "get"), GET);
    let asked = question(&mut run).await;
    asked.answer(sign_in("t0k")).unwrap();
    drop(run);
    assert_eq!(asking.await.unwrap().stdout, "");
}

#[tokio::test]
async fn two_runs_at_once_are_not_mixed_up() {
    let desk = Desk::open().unwrap();
    let mut one = desk.run(Some(account("one.example")), Vec::new(), SSH).unwrap();
    let mut two = desk.run(Some(account("two.example")), Vec::new(), SSH).unwrap();
    let first = start(program(&one, "get"), "protocol=https\nhost=one.example\n\n");
    let second = start(program(&two, "get"), "protocol=https\nhost=two.example\n\n");
    // The other way round, so that both are open at the same time.
    let (of_one, of_two) = (question(&mut one).await, question(&mut two).await);
    of_two.answer(sign_in("second")).unwrap();
    of_one.answer(sign_in("first")).unwrap();
    assert_eq!(first.await.unwrap().stdout, "username=mara\npassword=first\n");
    assert_eq!(second.await.unwrap().stdout, "username=mara\npassword=second\n");
    // The key of one does not open the server of the other.
    let said = start(program(&one, "get"), "protocol=https\nhost=two.example\n\n").await.unwrap();
    assert_eq!(said.stdout, "");
}

#[tokio::test]
async fn without_the_app_or_with_a_wrong_key_it_ends_by_itself() {
    let desk = Desk::open().unwrap();
    let run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    let mut wrong = program(&run, "get");
    wrong.env(KEY, "0".repeat(32));
    let (after_the_desk, after_the_run) = (program(&run, "get"), program(&run, "Something else? "));
    let failed = |said: Said| {
        assert_eq!((said.code, said.stdout.as_str()), (Some(1), ""));
        assert!(said.stderr.starts_with("asya-for-git-helper: "), "{}", said.stderr);
    };
    failed(start(wrong, GET).await.unwrap());
    drop(run);
    failed(start(after_the_run, "").await.unwrap());
    drop(desk);
    failed(start(after_the_desk, GET).await.unwrap());
    let mut alone = Command::new(helper());
    alone.arg("get").env_remove(KEY);
    failed(start(alone, GET).await.unwrap());
}

#[tokio::test]
async fn what_it_does_not_know_does_nothing() {
    let desk = Desk::open().unwrap();
    let run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    let said = start(program(&run, "capability"), "").await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(0), "version 0\n"));
    let said = start(program(&run, "get"), "nonsense\n").await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(0), ""));
    let mut two = program(&run, "get");
    two.arg("more");
    assert_eq!(start(two, "").await.unwrap().code, Some(2));
}

#[tokio::test]
async fn it_says_its_version_but_to_no_server() {
    let version = format!("Asya for Git helper {}\n", env!("CARGO_PKG_VERSION"));
    let mut alone = Command::new(helper());
    alone.arg("--version").env_remove(KEY).env_remove(ADDRESS);
    let said = start(alone, "").await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(0), version.as_str()));

    let desk = Desk::open().unwrap();
    let run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    let asking = program(&run, "--version");
    drop(run);
    assert_eq!(start(asking, "").await.unwrap().stdout, "", "as a question it gets no answer of ours");
}

/// A real question of OpenSSH: `ssh-keygen` reads a key with a passphrase.
#[cfg(unix)]
#[tokio::test]
async fn ssh_keygen_gets_the_passphrase() {
    use secrecy::ExposeSecret as _;
    let folder = tempfile::tempdir().unwrap();
    let key = folder.path().join("a key");
    let mut make = Command::new("ssh-keygen");
    make.args(["-q", "-t", "ed25519", "-N", "made-up", "-C", "test", "-f"]).arg(&key);
    assert_eq!(start(make, "").await.unwrap().code, Some(0));

    let desk = Desk::open().unwrap();
    let mut run = desk.run(None, Vec::new(), SSH).unwrap();
    let mut show = Command::new("ssh-keygen");
    show.arg("-y").arg("-f").arg(&key).env("SSH_ASKPASS", helper()).env("SSH_ASKPASS_REQUIRE", "force");
    show.env(asya_for_git_helper::ADDRESS, run.address()).env(KEY, run.key().expose_secret()).env_remove("SSH_ASKPASS_PROMPT");
    let showing = start(show, "");
    let asked = question(&mut run).await;
    let About::Passphrase { key: found, again: false, .. } = &asked.about else { panic!("{asked:?}") };
    // Older ones don't say which key.
    if let Some(found) = found {
        assert_eq!(found.path, key);
        assert!(found.fingerprint.as_ref().is_some_and(|print| print.starts_with("SHA256:")));
    }
    asked.answer(Answer::Text("made-up".into())).unwrap();
    let said = showing.await.unwrap();
    assert_eq!(said.code, Some(0), "{}", said.stderr);
    let public = std::fs::read_to_string(folder.path().join("a key.pub")).unwrap();
    assert_eq!(said.stdout.split_whitespace().nth(1), public.split_whitespace().nth(1));
}

/// For a server that is not the account's, the user's own askpass answers, and does not see our key.
#[cfg(unix)]
#[tokio::test]
async fn the_users_own_askpass_is_started() {
    let folder = tempfile::tempdir().unwrap();
    let own = folder.path().join("own askpass");
    std::fs::write(&own, "#!/bin/sh\necho \"$1$ASYA_FOR_GIT_KEY$ASYA_FOR_GIT_ADDRESS\"\n").unwrap();
    can_run(&own);
    let desk = Desk::open().unwrap();
    let run = desk.run(Some(account("git.example")), Vec::new(), SSH).unwrap();
    for (server, wanted) in [("other.example", Some("Username for 'https://other.example': \n")), ("git.example", None)] {
        let mut command = program(&run, &format!("Username for 'https://{server}': "));
        command.env(asya_for_git_helper::OWN_ASKPASS, &own);
        let said = start(command, "").await.unwrap();
        assert_eq!((said.code == Some(0)).then_some(said.stdout.as_str()), wanted, "{server}");
    }
    // Without one of their own there is no answer.
    let said = start(program(&run, "Username for 'https://other.example': "), "").await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(1), ""));
}

/// Its question would otherwise stay on the screen.
#[cfg(unix)]
#[tokio::test]
async fn the_users_own_askpass_ends_with_the_run() {
    let folder = tempfile::tempdir().unwrap();
    let (own, started) = (folder.path().join("askpass"), folder.path().join("started"));
    std::fs::write(&own, format!("#!/bin/sh\n: > '{}'\nexec sleep 600\n", started.display())).unwrap();
    can_run(&own);
    let desk = Desk::open().unwrap();
    let run = desk.run(None, Vec::new(), SSH).unwrap();
    let mut command = program(&run, "Username for 'https://other.example': ");
    command.env(asya_for_git_helper::OWN_ASKPASS, &own);
    let asking = start(command, "");
    timeout(SOON, async {
        while !started.exists() {
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();
    drop(run);
    // It holds the same output, so this waits for both to end.
    let said = asking.await.unwrap();
    assert_eq!((said.code, said.stdout.as_str()), (Some(1), ""));
}

/// Lets a file that a test has just written run. A process that another thread starts meanwhile holds all files open that are being written here, until it is its own program, and
/// what is open for writing can't be started ("Text file busy"). So the file that runs is a copy that this process never had open.
#[cfg(unix)]
fn can_run(file: &std::path::Path) {
    let script = "cp \"$0\" \"$0.new\" && chmod 755 \"$0.new\" && mv \"$0.new\" \"$0\"";
    assert!(std::process::Command::new("sh").args(["-c", script]).arg(file).status().unwrap().success());
}
