use proptest::prelude::*;

use super::*;
use crate::rule::tests::account;

/// One that says when a server asks.
const SSH: Ssh = Ssh::Version { major: 8, minor: 5 };

fn asked(host: &str) -> Asked {
    Asked { protocol: "https".into(), host: host.into(), path: Some("a/b.git".into()), user: None }
}

fn prompt(text: &str, asker: Option<u32>) -> Request {
    Request::Prompt(Prompt { text: text.into(), hint: None, asker })
}

fn sign_in() -> Answer {
    Answer::SignIn { user: "mara".into(), token: "t0k".into() }
}

/// Asks without a socket, answers, and gives what goes back.
async fn answered(run: &mut Run, request: Request, answer: impl FnOnce(Question)) -> Reply {
    let asker = Arc::clone(&run.asker);
    let deciding = tokio::spawn(async move { asker.decide(request).await });
    match run.next().await {
        Some(Event::Asked(question)) => answer(question),
        other => panic!("{other:?}"),
    }
    deciding.await.unwrap()
}

fn run(desk: &Desk) -> Run {
    desk.run(Some(account("git.example")), vec![RemoteAddress::parse("git@Git.example:a/b.git").unwrap()], SSH).unwrap()
}

#[tokio::test]
async fn the_sign_in_is_asked_for_its_own_server_only() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let get = |host| Request::Credential(Action::Get, asked(host));
    let reply = answered(&mut mine, get("git.example"), |question| {
        let About::SignIn { account, remote } = &question.about else { panic!("{question:?}") };
        assert_eq!((account.host.as_str(), remote.to_git().as_str()), ("git.example", "https://git.example/a/b.git"));
        question.answer(sign_in()).unwrap();
    })
    .await;
    assert!(matches!(reply, Reply::SignIn { user, .. } if user == "mara"));
    assert!(matches!(mine.asker.decide(get("evil.example")).await, Reply::No));
    let nobody = desk.run(None, Vec::new(), SSH).unwrap();
    assert!(matches!(nobody.asker.decide(get("git.example")).await, Reply::No));
    assert_eq!(nobody.settings(Path::new("/helper")), Ok(Vec::new()));
}

#[tokio::test]
async fn a_verdict_counts_only_for_what_was_given_here() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let of = |action| Request::Credential(action, asked("git.example"));
    // Sign-ins that did not come from here.
    assert!(matches!(mine.asker.decide(of(Action::Store)).await, Reply::Yes));
    assert!(matches!(mine.asker.decide(of(Action::Erase)).await, Reply::Yes));
    answered(&mut mine, of(Action::Get), |question| question.answer(sign_in()).unwrap()).await;
    mine.asker.decide(of(Action::Store)).await;
    assert!(matches!(mine.next().await, Some(Event::Accepted(account)) if account.user == "7"));
    mine.asker.decide(of(Action::Erase)).await;
    assert!(matches!(mine.next().await, Some(Event::Refused(_))));
}

#[tokio::test]
async fn after_two_refusals_in_a_row_nobody_is_asked() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let of = |action| Request::Credential(action, asked("git.example"));
    for action in [Action::Erase, Action::Store, Action::Erase, Action::Erase] {
        answered(&mut mine, of(Action::Get), |question| question.answer(sign_in()).unwrap()).await;
        mine.asker.decide(of(action)).await;
        mine.next().await.unwrap();
    }
    assert!(matches!(mine.asker.decide(of(Action::Get)).await, Reply::No));
}

#[tokio::test]
async fn nobody_types_a_token() {
    let desk = Desk::open().unwrap();
    let mine = run(&desk);
    for (text, is_own) in [
        ("Username for 'https://git.example/a/b.git': ", false),
        ("Password for 'https://mara@git.example': ", false),
        ("Username for 'https://other.example': ", true),
        ("Username for 'http://git.example': ", true),
    ] {
        let reply = mine.asker.decide(prompt(text, None)).await;
        assert!(if is_own { matches!(reply, Reply::Own) } else { matches!(reply, Reply::No) }, "{text}: {reply:?}");
    }
}

const PRINT: &str = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";

#[tokio::test]
async fn an_unknown_host_is_confirmed_by_its_fingerprint() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    for (host, is_of_a_remote) in [("git.example", true), ("jump.example", false)] {
        let text = format!(
            "The authenticity of host '{host} (192.0.2.1)' can't be established.\nED25519 key fingerprint is: {PRINT}\nThis key is not known by any other names.\nAre you sure you want to continue connecting (yes/no/[fingerprint])? "
        );
        let reply = answered(&mut mine, prompt(&text, None), |question| {
            let About::UnknownHost(unknown) = &question.about else { panic!("{question:?}") };
            assert_eq!((unknown.host.as_str(), unknown.is_of_a_remote), (host, is_of_a_remote));
            question.answer(Answer::Yes).unwrap();
        })
        .await;
        assert!(matches!(reply, Reply::Text(text) if text.expose_secret() == PRINT));
    }
}

#[tokio::test]
async fn another_key_for_the_address_is_told_and_never_offered() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let text = "Warning: the ED25519 host key for 'git.example' differs from the key for the IP address '192.0.2.1'\nOffending key for IP in /k:4\nAre you sure you want to continue connecting (yes/no)? ";
    assert!(matches!(mine.asker.decide(prompt(text, None)).await, Reply::No));
    let told = mine.next().await;
    let Some(Event::HostKeyDiffers { host, address, is_of_a_remote: true }) = &told else { panic!("{told:?}") };
    assert_eq!((host.as_str(), address.as_str()), ("git.example", "192.0.2.1"));
    mine.asker.decide(prompt(&text.replace("git.example", "other.example"), None)).await;
    assert!(matches!(mine.next().await, Some(Event::HostKeyDiffers { is_of_a_remote: false, .. })));
    assert!(matches!(mine.asker.decide(prompt("Please type 'yes' or 'no': ", None)).await, Reply::No));
}

#[tokio::test]
async fn a_wrong_passphrase_is_told_apart_from_a_first_question() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let folder = tempfile::tempdir().unwrap();
    let path = folder.path().join("id");
    let text = format!("Enter passphrase for key '{}': ", path.display());
    for (asker, wanted) in [(Some(1), false), (Some(1), true), (Some(2), false), (None, false), (None, true)] {
        let reply = answered(&mut mine, prompt(&text, asker), |question| {
            let About::Passphrase { key, name, again } = &question.about else { panic!("{question:?}") };
            assert_eq!((name.as_str(), *again), (path.to_str().unwrap(), wanted), "{asker:?}");
            // `ssh` cuts a longer path; then there is no key for certain.
            if name.len() < 100 {
                assert_eq!(key, &Some(KeyFile { path: path.clone(), fingerprint: None }));
            }
            question.answer(Answer::Text("made-up".into())).unwrap();
        })
        .await;
        assert!(matches!(reply, Reply::Text(text) if text.expose_secret() == "made-up"));
    }
}

/// The name of the user is a stranger's word; the server is what stands behind the last `@`.
#[tokio::test]
async fn a_password_is_asked_for_with_the_server_that_gets_it() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    for (who, user, host, is_of_a_remote) in [
        ("mara@git.example", "mara", "git.example", true),
        ("mara@github.com@evil.example", "mara@github.com", "evil.example", false),
        ("git.example@evil.example", "git.example", "evil.example", false),
    ] {
        let reply = answered(&mut mine, prompt(&format!("{who}'s password: "), None), |question| {
            assert_eq!(question.about, About::Password { user: user.into(), host: host.into(), is_of_a_remote, again: false });
            question.decline();
        })
        .await;
        assert!(matches!(reply, Reply::No));
    }
}

#[tokio::test]
async fn a_path_that_is_not_certain_is_no_key() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let cut = format!("Enter passphrase for key '/{}': ", "x".repeat(99)).into_bytes();
    for text in [cut, b"Enter passphrase for key '.ssh/id': ".to_vec(), b"Enter passphrase for key '/home/\xff': ".to_vec()] {
        let request = Request::Prompt(Prompt { text, hint: None, asker: None });
        let reply = answered(&mut mine, request, |question| {
            assert!(matches!(&question.about, About::Passphrase { key: None, .. }), "{question:?}");
            question.decline();
        })
        .await;
        assert!(matches!(reply, Reply::No));
    }
}

#[tokio::test]
async fn a_strangers_text_is_shown_plainly() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let reply = answered(&mut mine, prompt("(git@git.example) \u{1b}[2JPassword:\u{202e} ", None), |question| {
        assert_eq!(question.about, About::Other { text: "(git@git.example) \\u{1b}[2JPassword:\\u{202e} ".into(), warning: None });
    })
    .await;
    assert!(matches!(reply, Reply::No));
}

/// Before OpenSSH 8.5 a server's question comes without its name, so these texts can be a server's.
#[tokio::test]
async fn an_old_ssh_gets_nothing_that_is_remembered() {
    let desk = Desk::open().unwrap();
    for ssh in [Ssh::Version { major: 8, minor: 4 }, Ssh::Unknown] {
        let mut mine = desk.run(Some(account("git.example")), Vec::new(), ssh).unwrap();
        for text in [
            "Enter passphrase for key '/home/mara/.ssh/id_ed25519': ",
            "Enter passphrase: ",
            "git@git.example's password: ",
            "Enter PIN for ED25519-SK key /home/mara/.ssh/id: ",
            "Password: ",
        ] {
            let reply = answered(&mut mine, prompt(text, None), |question| {
                assert_eq!(question.about, About::Other { text: text.into(), warning: Some(NOBODY_SAYS_WHO) });
                question.answer(Answer::Text("typed".into())).unwrap();
            })
            .await;
            assert!(matches!(reply, Reply::Text(_)), "{text}");
        }
        // The user's own program could give the server a password that it keeps for another one.
        let reply = mine.asker.decide(prompt("Password for 'https://mara@other.example': ", None)).await;
        assert!(matches!(reply, Reply::No), "{reply:?}");
    }
    // Where there is no `ssh`, `ssh-keygen` signs, and no server speaks.
    let mut signing = desk.run(None, Vec::new(), Ssh::Missing).unwrap();
    answered(&mut signing, prompt("Enter passphrase: ", None), |question| {
        assert!(matches!(question.about, About::Passphrase { .. }), "{question:?}");
    })
    .await;
}

#[test]
fn an_answer_has_to_fit() {
    let other = About::Other { text: "?".into(), warning: None };
    let wanted = About::SignIn { account: account("git.example"), remote: RemoteAddress::parse("https://git.example/a").unwrap() };
    let give = |user: &str, token: &str| Answer::SignIn { user: user.into(), token: token.into() };
    assert_eq!(fitting(&other, Answer::Yes).unwrap_err(), WrongAnswer::Kind);
    assert_eq!(fitting(&other, sign_in()).unwrap_err(), WrongAnswer::Kind);
    assert_eq!(fitting(&wanted, Answer::Text("t0k".into())).unwrap_err(), WrongAnswer::Kind);
    for text in ["a\nb", "a\r", "a\0", &"x".repeat(ANSWER_MAX + 1)] {
        assert_eq!(fitting(&other, Answer::Text(text.into())).unwrap_err(), WrongAnswer::Unusable, "{text:?}");
    }
    for (user, token) in [("", "t"), ("mara", ""), ("mara\nhost=evil.example", "t"), ("mara", "t\nquit=1"), ("mara", "t\r")] {
        assert_eq!(fitting(&wanted, give(user, token)).unwrap_err(), WrongAnswer::Unusable, "{user:?} {token:?}");
    }
    assert!(fitting(&other, Answer::Text("x".repeat(ANSWER_MAX).into())).is_ok());
    assert!(fitting(&wanted, give("mara", &"x".repeat(TOKEN_MAX))).unwrap().write().is_some());
}

#[tokio::test]
async fn a_run_that_ends_takes_its_key_and_its_questions_along() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let key = mine.key().clone();
    assert!(desk.runs.find(&key).is_some());
    let asker = Arc::clone(&mine.asker);
    let deciding = tokio::spawn(async move { asker.decide(prompt("?", None)).await });
    let Some(Event::Asked(question)) = mine.next().await else { panic!("no question") };
    let gone = question.gone();
    assert!(!gone.is_cancelled());
    deciding.abort();
    gone.cancelled().await;
    // Nobody waits for it any more, and that is no error.
    assert_eq!(question.answer(Answer::Text("late".into())), Ok(()));
    drop(mine);
    assert!(desk.runs.find(&key).is_none());
}

#[tokio::test]
async fn without_the_desk_nothing_comes_any_more() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    drop(desk);
    assert!(mine.next().await.is_none());
}

#[tokio::test]
async fn the_end_comes_before_a_question_that_waits() {
    let desk = Desk::open().unwrap();
    let mut mine = run(&desk);
    let asker = Arc::clone(&mine.asker);
    let deciding = tokio::spawn(async move { asker.decide(prompt("?", None)).await });
    while mine.events.is_empty() {
        tokio::task::yield_now().await;
    }
    drop(desk);
    assert!(mine.next().await.is_none());
    drop(mine);
    assert!(matches!(deciding.await.unwrap(), Reply::No));
}

#[tokio::test]
async fn two_runs_have_two_keys_that_are_not_printed() {
    let desk = Desk::open().unwrap();
    let (one, two) = (run(&desk), run(&desk));
    assert_ne!(one.key().expose_secret(), two.key().expose_secret());
    assert_eq!(one.address(), two.address());
    assert!(!format!("{desk:?} {one:?}").contains(one.key().expose_secret()));
}

#[cfg(unix)]
mod socket {
    use std::{os::unix::fs::PermissionsExt as _, path::PathBuf};

    use tokio::net::UnixStream;

    use super::*;

    #[tokio::test]
    async fn the_door_is_the_users_alone_and_goes_with_the_desk() {
        let desk = Desk::open().unwrap();
        let folder = PathBuf::from(&desk.address).parent().unwrap().to_owned();
        assert_eq!(folder.metadata().unwrap().permissions().mode() & 0o777, 0o700);
        drop(desk);
        timeout(Duration::from_secs(10), async {
            while folder.exists() {
                sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .unwrap();
    }

    #[tokio::test]
    async fn a_visitor_without_the_key_or_with_nonsense_hears_nothing() {
        let desk = Desk::open().unwrap();
        let mine = run(&desk);
        let wrong = Call { key: "0".repeat(32).into(), request: prompt("?", None) }.write().unwrap();
        for message in [&wrong[..], b"\x04\0\0\0abcd", b"\xff\xff\xff\xff", b"GET / HTTP/1.1\r\n\r\n"] {
            let mut visitor = UnixStream::connect(&desk.address).await.unwrap();
            visitor.write_all(message).await.unwrap();
            assert!(wire::hear(&mut visitor).await.is_err());
        }
        assert!(mine.events.is_empty());
    }

    #[tokio::test]
    async fn one_that_goes_away_leaves_a_question_that_is_gone() {
        let desk = Desk::open().unwrap();
        let mut mine = run(&desk);
        let call = |text| Call { key: mine.key().clone(), request: prompt(text, None) }.write().unwrap();
        let (first, second) = (call("first"), call("second"));
        let mut visitor = UnixStream::connect(&desk.address).await.unwrap();
        visitor.write_all(&first).await.unwrap();
        let Some(Event::Asked(question)) = mine.next().await else { panic!("no question") };
        drop(visitor);
        question.gone().cancelled().await;
        // It is not in the way of the next.
        let mut visitor = UnixStream::connect(&desk.address).await.unwrap();
        visitor.write_all(&second).await.unwrap();
        let Some(Event::Asked(question)) = mine.next().await else { panic!("no question") };
        assert_eq!(question.about, About::Other { text: "second".into(), warning: None });
        question.answer(Answer::Text("yes".into())).unwrap();
        assert!(matches!(Reply::read(&wire::hear(&mut visitor).await.unwrap()), Some(Reply::Taken)));
        assert!(matches!(Reply::read(&wire::hear(&mut visitor).await.unwrap()), Some(Reply::Text(_))));
    }
}

proptest! {
    #[test]
    fn comparing_agrees_with_equality(a in "[ab]{0,4}", b in "[ab]{0,4}") {
        prop_assert_eq!(same(&a, &b), a == b);
    }
}
