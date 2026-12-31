//! The protocol between `git` and its credential helpers (gitcredentials(7), git-credential(1)): lines of `key=value`, and an empty one at the end.
//!
//! Only what names the remote is read. `git` also passes on `password`, `password_expiry_utc`, `wwwauth[]` and, from 2.46, `capability[]`, `authtype`,
//! `state[]`, `continue` and `ephemeral`. None of them helps here: our tokens are passwords, which every version takes and which need no second
//! step, and how long one counts is kept by the app, which renews it.

use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing};

use crate::wire::{Asked, Bytes};

/// Reads what `git` asks for. As in `git` the last of two lines with one key counts. None if there is no protocol or no host, or they are no text.
pub(crate) fn read(input: &[u8]) -> Option<Asked> {
    let (mut protocol, mut host, mut path, mut user) = (None, None, None, None);
    for line in input.split(|byte| *byte == b'\n').take_while(|line| !line.is_empty()) {
        let at = line.iter().position(|byte| *byte == b'=')?;
        let place = match &line[..at] {
            b"protocol" => &mut protocol,
            b"host" => &mut host,
            b"path" => &mut path,
            b"username" => &mut user,
            _ => continue,
        };
        *place = Some(std::str::from_utf8(&line[at + 1..]).ok()?.to_owned());
    }
    Some(Asked { protocol: protocol?, host: host?, path, user })
}

/// The answer. The app made sure that neither has a line end.
pub(crate) fn write(user: &str, token: &SecretString) -> Bytes {
    let parts = ["username=", user, "\npassword=", token.expose_secret(), "\n"];
    let mut out = Zeroizing::new(Vec::with_capacity(parts.iter().map(|part| part.len()).sum()));
    for part in parts {
        out.extend_from_slice(part.as_bytes());
    }
    out
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_question_of_git_is_read() {
        let asked = read(b"capability[]=authtype\nprotocol=https\nhost=git.example:8443\npath=a/b=c.git\nusername=mara\nwwwauth[]=Basic realm=\"x\"\n\nhost=no\n");
        let wanted =
            Asked { protocol: "https".into(), host: "git.example:8443".into(), path: Some("a/b=c.git".into()), user: Some("mara".into()) };
        assert_eq!(asked, Some(wanted));
    }

    #[test]
    fn half_a_question_is_none() {
        for input in
            [&b""[..], b"\n", b"protocol=https\n", b"host=git.example\n", b"protocol=https\nhost\n", b"protocol=https\nhost=\xff\n"]
        {
            assert_eq!(read(input), None);
        }
    }

    #[test]
    fn an_answer_is_two_lines() {
        assert_eq!(*write("mara", &"t0k".into()), b"username=mara\npassword=t0k\n");
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(input in proptest::collection::vec(prop_oneof![Just(b'\n'), Just(b'='), any::<u8>()], 0..100)) {
            let _ = read(&input);
        }

        #[test]
        fn no_value_becomes_a_line_of_its_own(host in "[^\n]{0,30}", path in "[^\n]{0,30}") {
            let asked = read(format!("protocol=https\nhost={host}\npath={path}\n\n").as_bytes()).unwrap();
            prop_assert_eq!((asked.host, asked.path), (host, Some(path)));
        }
    }
}
