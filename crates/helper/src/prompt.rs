//! What `git` and `ssh` ask an askpass program, read from their texts.
//!
//! The texts of OpenSSH are no interface. They were read in `sshconnect.c`, `sshconnect2.c`, `readpass.c` and `ssh-keygen.c` of OpenSSH 9.2 (Debian 12), 9.8,
//! 10.0, 10.2 and 10.7, and in Microsoft's copy of it. Between 10.0 and 10.2 `key fingerprint is SHA256:….` became `key fingerprint is: SHA256:…`, and
//! `ssh-keygen` began to name the key it wants the passphrase of. Only these forms are recognised, from the first to the last character; everything
//! else is a text that is shown.
//!
//! Parts of a text can be a stranger's: user and host stand in a remote's address, and a server writes the questions of `keyboard-interactive`. So a
//! question is told by both its ends, and that for a password, whose *start* is the user's name, is looked at first. A server's question begins with
//! `(user@host) ` and is never recognised as another, but only since OpenSSH 8.5: whether that can be relied on, [`crate::Ssh`] says.

use asya_for_git_model::is_hidden;

use crate::wire::Asked;

/// The most characters of a text that are shown.
const SHOWN: usize = 4000;
/// `ssh` cuts the path of a key after 100 bytes, and says nothing about it.
const PATH_CUT: usize = 100;

const CONTINUE: &str = "Are you sure you want to continue connecting (yes/no/[fingerprint])? ";
const CONTINUE_OTHER_ADDRESS: &str = "\nAre you sure you want to continue connecting (yes/no)? ";
const OTHER_KINDS: &str = "but keys of different type are already known for this host.";
/// In the place of the host's address, if `ssh` reaches it through another program.
const NO_ADDRESS: &str = "<no hostip for proxy command>";

/// An SSH server whose key is not known yet. Whoever says yes has compared the fingerprint with what the server's owner publishes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownHost {
    /// Its name as `ssh` uses it: what `~/.ssh/config` makes of the one in the remote's address.
    pub host: String,
    /// The port, if it is not 22.
    pub port: Option<u16>,
    /// The network address it was reached at. None behind a proxy.
    pub address: Option<String>,
    /// `ED25519`, `ECDSA`, `RSA`…
    pub key_kind: String,
    /// `SHA256:…`
    pub fingerprint: String,
    /// A key of another kind is known for this host. That can be harmless, or somebody else who has only this kind to show.
    pub other_kinds_known: bool,
    /// What else `ssh` says, such as other names with the same key, for the details.
    pub more: String,
    /// Whether a remote of the repository names this host. If not, it is a server behind a name of `~/.ssh/config`, a jump host, or that of a
    /// submodule.
    pub is_of_a_remote: bool,
}

/// A text, recognised.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Read {
    /// `git` or Git LFS wants a name or password for a server.
    Remote(Asked),
    Host(UnknownHost),
    /// The host is known, but another key is known for its address.
    AddressDiffers {
        host: String,
        address: String,
    },
    /// `ssh` did not understand the answer about a host.
    HostAgain,
    /// The path of the key, if the text has it, and whether it is whole.
    Passphrase(Option<(String, bool)>),
    Password {
        user: String,
        host: String,
    },
    Pin {
        kind: String,
        key: Option<String>,
    },
    Touch {
        kind: String,
        fingerprint: String,
    },
    /// Yes or no.
    Confirm,
    /// Only to be read; it goes away by itself.
    Notice,
    Other,
}

/// Recognises a text. `hint` is what `ssh` says about it in `SSH_ASKPASS_PROMPT`.
pub(crate) fn read(text: &str, hint: Option<&str>) -> Read {
    let known = match text.strip_suffix("'s password: ") {
        Some(before) => password(before),
        None => [remote, host, address_differs, host_again, passphrase, pin].iter().find_map(|read| read(text)),
    };
    // The hint comes last: the variable can also be left over from whoever started the app, and a passphrase is no question for a yes.
    known.unwrap_or_else(|| match hint {
        Some("none") => touch(text).unwrap_or(Read::Notice),
        Some("confirm") => Read::Confirm,
        _ => Read::Other,
    })
}

/// A text for people: hidden characters are made visible, line ends stay, and a very long one is cut.
pub(crate) fn shown(text: &str) -> String {
    let mut out = String::with_capacity(text.len().min(SHOWN));
    for (number, letter) in text.chars().enumerate() {
        if number == SHOWN {
            out.push('…');
            break;
        }
        if is_hidden(letter) && letter != '\n' {
            out.extend(letter.escape_unicode());
        } else {
            out.push(letter);
        }
    }
    out
}

/// `Username for 'https://git.example': `, with the path if `credential.useHttpPath` is on. Git LFS writes `Username for "https://git.example/a/b"`.
fn remote(text: &str) -> Option<Read> {
    let rest = text.strip_prefix("Username for ").or_else(|| text.strip_prefix("Password for "))?;
    let address = within(rest, "'", "': ").or_else(|| within(rest, "\"", "\""))?;
    let (protocol, rest) = address.split_once("://")?;
    let (server, path) = rest.split_once('/').map_or((rest, None), |(server, path)| (server, Some(path)));
    let (user, host) = server.rsplit_once('@').map_or((None, server), |(user, host)| (Some(user), host));
    Some(Read::Remote(Asked {
        protocol: protocol.to_owned(),
        host: host.to_owned(),
        path: path.map(str::to_owned),
        user: user.map(str::to_owned),
    }))
}

fn host(text: &str) -> Option<Read> {
    let mut lines = text.strip_suffix(CONTINUE)?.strip_suffix('\n')?.split('\n');
    let first = lines.next()?.strip_prefix("The authenticity of host '")?;
    let (inside, other_kinds_known) = match first.strip_suffix("' can't be established.") {
        Some(inside) => (inside, false),
        None if lines.next()? == OTHER_KINDS => (first.strip_suffix("' can't be established")?, true),
        None => return None,
    };
    let (name, address) = inside.strip_suffix(')')?.split_once(" (")?;
    let (host, port) = host_and_port(name)?;
    let address = if address == NO_ADDRESS { None } else { Some(host_and_port(address)?.0) };
    let (key_kind, fingerprint) = lines.next()?.split_once(" key fingerprint is")?;
    let fingerprint = fingerprint.strip_prefix(": ").or_else(|| fingerprint.strip_prefix(' ')?.strip_suffix('.'))?;
    if !is_kind(key_kind) || !is_fingerprint(fingerprint) {
        return None;
    }
    Some(Read::Host(UnknownHost {
        host,
        port,
        address,
        key_kind: key_kind.to_owned(),
        fingerprint: fingerprint.to_owned(),
        other_kinds_known,
        more: shown(&lines.collect::<Vec<_>>().join("\n")),
        is_of_a_remote: false,
    }))
}

/// Only with `CheckHostIP`, which is off since OpenSSH 8.5 unless the user turned it on.
fn address_differs(text: &str) -> Option<Read> {
    let line = text.strip_suffix(CONTINUE_OTHER_ADDRESS)?.split('\n').next()?;
    let (kind, rest) = line.strip_prefix("Warning: the ")?.split_once(" host key for '")?;
    let (host, address) = rest.strip_suffix('\'')?.split_once("' differs from the key for the IP address '")?;
    let is_good = is_kind(kind) && is_name(host) && is_name(address);
    is_good.then(|| Read::AddressDiffers { host: host.to_owned(), address: address.to_owned() })
}

fn host_again(text: &str) -> Option<Read> {
    ["Please type 'yes' or 'no': ", "Please type 'yes', 'no' or the fingerprint: "].contains(&text).then_some(Read::HostAgain)
}

fn passphrase(text: &str) -> Option<Read> {
    let rest = text.strip_prefix("Enter passphrase")?;
    if rest == ": " {
        return Some(Read::Passphrase(None));
    }
    let (path, is_whole) = match within(rest, " for key '", "': ") {
        Some(path) => (path, path.len() < PATH_CUT),
        // From `ssh-keygen`, with which `git` signs.
        None => (within(rest, " for \"", "\": ")?, true),
    };
    is_path(path).then(|| Read::Passphrase(Some((path.to_owned(), is_whole))))
}

fn password(before: &str) -> Option<Read> {
    let (user, host) = before.rsplit_once('@')?;
    (is_name(user) && is_name(host)).then(|| Read::Password { user: user.to_owned(), host: host.to_owned() })
}

/// `Enter PIN for ED25519-SK key /home/mara/.ssh/id_ed25519_sk: `; without the path from `ssh-keygen`.
fn pin(text: &str) -> Option<Read> {
    let rest = within(text, "Enter PIN for ", ": ")?;
    let (kind, key) = match rest.split_once(" key ") {
        Some((kind, path)) => (kind, Some(path)),
        None => (rest.strip_suffix(" key")?, None),
    };
    (is_kind(kind) && key.is_none_or(is_path)).then(|| Read::Pin { kind: kind.to_owned(), key: key.map(str::to_owned) })
}

fn touch(text: &str) -> Option<Read> {
    let (kind, fingerprint) = text.strip_prefix("Confirm user presence for key ")?.split_once(' ')?;
    (is_kind(kind) && is_fingerprint(fingerprint)).then(|| Read::Touch { kind: kind.to_owned(), fingerprint: fingerprint.to_owned() })
}

fn within<'a>(text: &'a str, start: &str, end: &str) -> Option<&'a str> {
    text.strip_prefix(start)?.strip_suffix(end)
}

/// `git.example`, `[git.example]:2222`
fn host_and_port(text: &str) -> Option<(String, Option<u16>)> {
    let (host, port) = match text.strip_prefix('[').and_then(|rest| rest.rsplit_once("]:")) {
        Some((host, port)) => (host, Some(port.parse().ok()?)),
        None => (text, None),
    };
    is_name(host).then(|| (host.to_owned(), port))
}

/// Of a user or a host: nothing with which it could look like more than that.
fn is_name(text: &str) -> bool {
    !text.is_empty() && !text.contains(|letter: char| letter.is_whitespace() || is_hidden(letter) || "'\"()<>".contains(letter))
}

/// `ED25519`, `ECDSA-SK-CERT`
fn is_kind(text: &str) -> bool {
    (1..=40).contains(&text.len()) && text.bytes().all(|byte| byte.is_ascii_uppercase() || byte.is_ascii_digit() || byte == b'-')
}

fn is_path(text: &str) -> bool {
    !text.is_empty() && !text.contains(is_hidden)
}

/// `SHA256:` and 43 characters, or `MD5:` and 16 bytes if the user set `FingerprintHash`.
fn is_fingerprint(text: &str) -> bool {
    if let Some(hash) = text.strip_prefix("SHA256:") {
        return hash.len() == 43 && hash.bytes().all(|byte| byte.is_ascii_alphanumeric() || b"+/".contains(&byte));
    }
    text.strip_prefix("MD5:").is_some_and(|hash| {
        hash.split(':').count() == 16 && hash.split(':').all(|pair| pair.len() == 2 && pair.bytes().all(|byte| byte.is_ascii_hexdigit()))
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const PRINT: &str = "SHA256:+DiY3wvvV6TuJJhbpZisF/zLDA0zPMSvHdkr4UvCOqU";

    fn unknown() -> UnknownHost {
        UnknownHost {
            host: "git.example".into(),
            port: None,
            address: Some("192.0.2.1".into()),
            key_kind: "ED25519".into(),
            fingerprint: PRINT.into(),
            other_kinds_known: false,
            more: "This key is not known by any other names.".into(),
            is_of_a_remote: false,
        }
    }

    #[test]
    fn an_unknown_host_of_every_version() {
        // 9.2 to 10.0
        let old = format!(
            "The authenticity of host 'git.example (192.0.2.1)' can't be established.\nED25519 key fingerprint is {PRINT}.\nThis key is not known by any other names.\n{CONTINUE}"
        );
        // 10.2 and newer
        let new = old.replace(&format!("is {PRINT}."), &format!("is: {PRINT}"));
        assert_eq!(read(&old, None), Read::Host(unknown()));
        assert_eq!(read(&new, None), Read::Host(unknown()));
    }

    #[test]
    fn an_unknown_host_with_all_that_can_be_said() {
        let text = format!(
            "The authenticity of host '[git.example]:2222 ([2001:db8::1]:2222)' can't be established\n{OTHER_KINDS}\nECDSA key fingerprint is: MD5:{}\nNo matching host key fingerprint found in DNS.\nThis host key is known by the following other names/addresses:\n    ~/.ssh/known_hosts:3: old.example\n{CONTINUE}",
            ["0a"; 16].join(":")
        );
        let wanted = UnknownHost {
            port: Some(2222),
            address: Some("2001:db8::1".into()),
            key_kind: "ECDSA".into(),
            fingerprint: format!("MD5:{}", ["0a"; 16].join(":")),
            other_kinds_known: true,
            more: "No matching host key fingerprint found in DNS.\nThis host key is known by the following other names/addresses:\n    ~/.ssh/known_hosts:3: old.example".into(),
            ..unknown()
        };
        assert_eq!(read(&text, None), Read::Host(wanted));
        let proxy = format!(
            "The authenticity of host 'git.example ({NO_ADDRESS})' can't be established.\nED25519 key fingerprint is: {PRINT}\nThis key is not known by any other names.\n{CONTINUE}"
        );
        assert_eq!(read(&proxy, None), Read::Host(UnknownHost { address: None, ..unknown() }));
    }

    #[test]
    fn a_host_that_is_not_as_it_should_be_is_only_a_text() {
        let good = format!(
            "The authenticity of host 'git.example (192.0.2.1)' can't be established.\nED25519 key fingerprint is: {PRINT}\n{CONTINUE}"
        );
        assert!(matches!(read(&good, None), Read::Host(_)));
        for (part, other) in [
            ("git.example", "git.example (192.0.2.1)' can't be established.\nED25519"),
            ("git.example", "git\u{202e}.example"),
            ("git.example", ""),
            ("192.0.2.1", "a b"),
            ("ED25519", "good key, ED25519"),
            ("SHA256:", "SHA257:"),
            (PRINT, "SHA256:short"),
            (CONTINUE, "Your token: "),
            ("established.", "established"),
        ] {
            assert_eq!(read(&good.replacen(part, other, 1), None), Read::Other, "{part} {other:?}");
        }
    }

    #[test]
    fn an_address_with_another_key() {
        let text = format!(
            "Warning: the ED25519 host key for 'git.example' differs from the key for the IP address '192.0.2.1'\nOffending key for IP in /home/mara/.ssh/known_hosts:4\nMatching host key in /home/mara/.ssh/known_hosts:7{CONTINUE_OTHER_ADDRESS}"
        );
        assert_eq!(read(&text, None), Read::AddressDiffers { host: "git.example".into(), address: "192.0.2.1".into() });
        assert_eq!(read("Please type 'yes', 'no' or the fingerprint: ", None), Read::HostAgain);
        assert_eq!(read("Please type 'yes' or 'no': ", None), Read::HostAgain);
    }

    #[test]
    fn secrets_of_the_users_own() {
        let key = |path: &str, whole| Read::Passphrase(Some((path.to_owned(), whole)));
        let long = format!("/home/mara/{}", "x".repeat(89));
        for (text, wanted) in [
            ("Enter passphrase for key '/home/mara/.ssh/id_ed25519': ".to_owned(), key("/home/mara/.ssh/id_ed25519", true)),
            ("Enter passphrase for key '/home/o'neil/.ssh/a key': ".to_owned(), key("/home/o'neil/.ssh/a key", true)),
            (format!("Enter passphrase for key '{long}': "), key(&long, false)),
            ("Enter passphrase for \"/home/mara/.ssh/id_ed25519\": ".to_owned(), key("/home/mara/.ssh/id_ed25519", true)),
            ("Enter passphrase: ".to_owned(), Read::Passphrase(None)),
            ("git@git.example's password: ".to_owned(), Read::Password { user: "git".into(), host: "git.example".into() }),
            (
                "Enter PIN for ED25519-SK key /home/mara/.ssh/id_ed25519_sk: ".to_owned(),
                Read::Pin { kind: "ED25519-SK".into(), key: Some("/home/mara/.ssh/id_ed25519_sk".into()) },
            ),
            ("Enter PIN for ECDSA-SK key: ".to_owned(), Read::Pin { kind: "ECDSA-SK".into(), key: None }),
        ] {
            assert_eq!(read(&text, None), wanted, "{text}");
        }
    }

    /// A server, or a remote's address, that would like the user's passphrase.
    #[test]
    fn a_strangers_words_are_not_taken_for_a_question_about_a_key() {
        for text in [
            "(git@evil.example) Enter passphrase for key '/home/mara/.ssh/id_ed25519': ",
            "(git@evil.example) \nEnter passphrase for key '/home/mara/.ssh/id_ed25519': ",
            "Enter passphrase for key '/home/mara/.ssh/id_ed25519': @evil.example's password: ",
            "Enter PIN for ED25519-SK key /home/mara/.ssh/id@evil.example's password: ",
            "Username for 'https://git.example@evil.example's password: ",
            "Enter passphrase for key 'a\n\nb': ",
            "Enter passphrase for key '': ",
            "Enter PIN for your bank key: ",
            "",
        ] {
            assert_eq!(read(text, None), Read::Other, "{text}");
        }
    }

    #[test]
    fn what_ssh_marks_is_taken_as_that() {
        let touch = format!("Confirm user presence for key ED25519-SK {PRINT}");
        assert_eq!(read(&touch, Some("none")), Read::Touch { kind: "ED25519-SK".into(), fingerprint: PRINT.into() });
        assert_eq!(read("Look here", Some("none")), Read::Notice);
        assert_eq!(read("Add key a (b) to agent?", Some("confirm")), Read::Confirm);
        assert_eq!(read(&touch, None), Read::Other);
        assert_eq!(read("Enter passphrase: ", Some("something new")), Read::Passphrase(None));
    }

    #[test]
    fn a_hint_that_was_left_over_changes_no_question() {
        let host = format!(
            "The authenticity of host 'git.example (192.0.2.1)' can't be established.\nED25519 key fingerprint is: {PRINT}\n{CONTINUE}"
        );
        for text in [
            "Enter passphrase for key '/home/mara/.ssh/id_ed25519': ",
            "Enter passphrase: ",
            "git@git.example's password: ",
            "Enter PIN for ED25519-SK key: ",
            "Username for 'https://git.example': ",
            &host,
        ] {
            let wanted = read(text, None);
            assert_ne!(wanted, Read::Other, "{text}");
            for hint in ["confirm", "none"] {
                assert_eq!(read(text, Some(hint)), wanted, "{hint}: {text}");
            }
        }
    }

    #[test]
    fn a_remote_of_git_and_of_git_lfs() {
        let asked = |user: Option<&str>, path: Option<&str>| {
            Read::Remote(Asked {
                protocol: "https".into(),
                host: "git.example:8443".into(),
                path: path.map(str::to_owned),
                user: user.map(str::to_owned),
            })
        };
        assert_eq!(read("Username for 'https://git.example:8443': ", None), asked(None, None));
        assert_eq!(read("Password for 'https://mara@git.example:8443/lab/a.git': ", None), asked(Some("mara"), Some("lab/a.git")));
        assert_eq!(read("Password for \"https://git.example:8443/lab/a.git\"", None), asked(None, Some("lab/a.git")));
        assert_eq!(read("Password: ", None), Read::Other);
    }

    #[test]
    fn hidden_characters_are_seen_and_long_texts_end() {
        assert_eq!(shown("a\nb\u{1b}[2J\u{202e}\r"), "a\nb\\u{1b}[2J\\u{202e}\\u{d}");
        assert_eq!(shown(&"ü".repeat(SHOWN + 5)).chars().count(), SHOWN + 1);
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(text in "(Enter |The authenticity of host '|Username for |\\(a@b\\) )?.{0,60}(': |: |'s password: )?", bytes in ".{0,60}") {
            let _ = (read(&text, None), read(&bytes, Some("none")));
        }

        #[test]
        fn a_servers_question_is_always_only_a_text(question in "(.|\n){0,80}") {
            prop_assert_eq!(read(&format!("(git@git.example) {question}"), None), Read::Other);
        }

        #[test]
        fn nothing_hidden_is_shown(text in "(.|\n){0,80}") {
            prop_assert!(!shown(&text).contains(|letter| is_hidden(letter) && letter != '\n'));
        }
    }
}
