//! What the small program and the app say to each other. The program calls once; the app says at once that it heard, and later its answer.
//!
//! A message is its length and then its fields, each with its own length (little endian). Buffers are made in their full size at the start and
//! wiped at the end, so no copy of a secret stays behind.

use std::io::{self, Read};

use secrecy::{ExposeSecret as _, SecretString, zeroize::Zeroizing};
use tokio::io::{AsyncRead, AsyncReadExt as _};

/// The program and the app come from one package. While it is being updated they may differ for a moment, and then nothing is answered.
const VERSION: &str = "1";
/// The longest message, in bytes.
pub(crate) const LONGEST: usize = 64 * 1024;
/// In the place of a length: there is no such field.
const ABSENT: u32 = u32::MAX;

/// Bytes that are wiped.
pub(crate) type Bytes = Zeroizing<Vec<u8>>;

/// What `git` wants of a credential helper.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Action {
    Get,
    Store,
    Erase,
}

impl Action {
    pub(crate) fn parse(word: &str) -> Option<Self> {
        Some(match word {
            "get" => Self::Get,
            "store" => Self::Store,
            "erase" => Self::Erase,
            _ => return None,
        })
    }

    fn word(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Store => "store",
            Self::Erase => "erase",
        }
    }
}

/// For what `git` wants a sign-in, in its own words.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Asked {
    pub(crate) protocol: String,
    /// With the port, if one stands in the address.
    pub(crate) host: String,
    /// Decoded and without the slash at its start; only if `credential.useHttpPath` is on.
    pub(crate) path: Option<String>,
    pub(crate) user: Option<String>,
}

/// A question as `git` or `ssh` puts it to an askpass program.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Prompt {
    pub(crate) text: Vec<u8>,
    /// `SSH_ASKPASS_PROMPT`
    pub(crate) hint: Option<String>,
    /// Which program asks. None on Windows, where the standard library doesn't tell.
    pub(crate) asker: Option<u32>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Request {
    Credential(Action, Asked),
    Prompt(Prompt),
}

/// What the program says.
#[derive(Debug)]
pub(crate) struct Call {
    pub(crate) key: SecretString,
    pub(crate) request: Request,
}

impl Call {
    /// None if it is too long.
    pub(crate) fn write(&self) -> Option<Bytes> {
        let (version, key) = (Some(VERSION.as_bytes()), Some(self.key.expose_secret().as_bytes()));
        match &self.request {
            Request::Credential(action, asked) => message(&[
                version,
                key,
                Some(action.word().as_bytes()),
                Some(asked.protocol.as_bytes()),
                Some(asked.host.as_bytes()),
                asked.path.as_deref().map(str::as_bytes),
                asked.user.as_deref().map(str::as_bytes),
            ]),
            Request::Prompt(prompt) => {
                let asker = prompt.asker.map(|asker| asker.to_string());
                message(&[
                    version,
                    key,
                    Some(b"prompt"),
                    Some(&prompt.text),
                    prompt.hint.as_deref().map(str::as_bytes),
                    asker.as_deref().map(str::as_bytes),
                ])
            }
        }
    }

    /// None if it is none of ours.
    pub(crate) fn read(message: &[u8]) -> Option<Self> {
        let mut fields = Fields(message);
        if fields.text()? != VERSION {
            return None;
        }
        let key = SecretString::from(fields.text()?);
        let request = match fields.text()? {
            "prompt" => {
                let text = fields.bytes()?.to_vec();
                let hint = fields.maybe_text()?.map(str::to_owned);
                let asker = fields.maybe_text()?.map(str::parse::<u32>).transpose().ok()?;
                Request::Prompt(Prompt { text, hint, asker })
            }
            word => {
                let action = Action::parse(word)?;
                let (protocol, host) = (fields.text()?.to_owned(), fields.text()?.to_owned());
                let (path, user) = (fields.maybe_text()?.map(str::to_owned), fields.maybe_text()?.map(str::to_owned));
                Request::Credential(action, Asked { protocol, host, path, user })
            }
        };
        fields.0.is_empty().then_some(Self { key, request })
    }
}

/// What the app says.
#[derive(Debug)]
pub(crate) enum Reply {
    /// It heard the question; the answer may take a while.
    Taken,
    /// Nothing, from anybody.
    No,
    /// The user's own askpass program is to be asked.
    Own,
    /// Yes, or: heard.
    Yes,
    /// This text.
    Text(SecretString),
    SignIn {
        user: String,
        token: SecretString,
    },
}

impl Reply {
    /// None if it is too long.
    pub(crate) fn write(&self) -> Option<Bytes> {
        let word: &[u8] = match self {
            Self::Taken => b"taken",
            Self::No => b"no",
            Self::Own => b"own",
            Self::Yes => b"yes",
            Self::Text(text) => return message(&[Some(b"text"), Some(text.expose_secret().as_bytes())]),
            Self::SignIn { user, token } => {
                return message(&[Some(b"sign-in"), Some(user.as_bytes()), Some(token.expose_secret().as_bytes())]);
            }
        };
        message(&[Some(word)])
    }

    /// None if it is none of ours.
    pub(crate) fn read(message: &[u8]) -> Option<Self> {
        let mut fields = Fields(message);
        let reply = match fields.text()? {
            "taken" => Self::Taken,
            "no" => Self::No,
            "own" => Self::Own,
            "yes" => Self::Yes,
            "text" => Self::Text(fields.text()?.into()),
            "sign-in" => Self::SignIn { user: fields.text()?.to_owned(), token: fields.text()?.into() },
            _ => return None,
        };
        fields.0.is_empty().then_some(reply)
    }
}

/// None if it is too long.
fn message(fields: &[Option<&[u8]>]) -> Option<Bytes> {
    let length = fields.iter().map(|field| 4 + field.map_or(0, <[u8]>::len)).sum::<usize>();
    if length > LONGEST {
        return None;
    }
    let mut out = Zeroizing::new(Vec::with_capacity(4 + length));
    out.extend_from_slice(&u32::try_from(length).ok()?.to_le_bytes());
    for field in fields {
        let length = field.map_or(Some(ABSENT), |field| u32::try_from(field.len()).ok())?;
        out.extend_from_slice(&length.to_le_bytes());
        out.extend_from_slice(field.unwrap_or_default());
    }
    Some(out)
}

/// The fields that are still to be read.
struct Fields<'a>(&'a [u8]);

impl<'a> Fields<'a> {
    /// The outer None: broken off. The inner one: there is no such field.
    #[allow(clippy::option_option, reason = "the outer one says that the message was cut off, the inner one that the field is empty")]
    fn field(&mut self) -> Option<Option<&'a [u8]>> {
        let (length, rest) = self.0.split_first_chunk::<4>()?;
        let length = u32::from_le_bytes(*length);
        if length == ABSENT {
            self.0 = rest;
            return Some(None);
        }
        let (field, rest) = rest.split_at_checked(usize::try_from(length).ok()?)?;
        self.0 = rest;
        Some(Some(field))
    }

    fn bytes(&mut self) -> Option<&'a [u8]> {
        self.field()?
    }

    fn text(&mut self) -> Option<&'a str> {
        std::str::from_utf8(self.bytes()?).ok()
    }

    #[allow(clippy::option_option, reason = "the outer one says that the message was cut off, the inner one that the field is empty")]
    fn maybe_text(&mut self) -> Option<Option<&'a str>> {
        self.field()?.map(std::str::from_utf8).transpose().ok()
    }
}

fn room(length: [u8; 4]) -> io::Result<Bytes> {
    let length = usize::try_from(u32::from_le_bytes(length)).ok().filter(|length| *length <= LONGEST);
    Ok(Zeroizing::new(vec![0; length.ok_or(io::ErrorKind::InvalidData)?]))
}

/// One message, for the program.
pub(crate) fn receive(from: &mut impl Read) -> io::Result<Bytes> {
    let mut length = [0; 4];
    from.read_exact(&mut length)?;
    let mut message = room(length)?;
    from.read_exact(&mut message)?;
    Ok(message)
}

/// One message, for the app.
pub(crate) async fn hear(from: &mut (impl AsyncRead + Unpin)) -> io::Result<Bytes> {
    let mut length = [0; 4];
    from.read_exact(&mut length).await?;
    let mut message = room(length)?;
    from.read_exact(&mut message).await?;
    Ok(message)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn round(call: &Call) -> Call {
        let message = call.write().unwrap();
        Call::read(&receive(&mut &message[..]).unwrap()).unwrap()
    }

    #[test]
    fn an_answer_arrives_as_it_was_sent() {
        for reply in [
            Reply::Taken,
            Reply::No,
            Reply::Own,
            Reply::Yes,
            Reply::Text("a secret".into()),
            Reply::SignIn { user: "mara".into(), token: "t".into() },
        ] {
            let message = reply.write().unwrap();
            let read = Reply::read(&receive(&mut &message[..]).unwrap()).unwrap();
            assert_eq!(*read.write().unwrap(), *message);
        }
    }

    #[test]
    fn nothing_secret_is_printed() {
        let asked = Asked { protocol: "https".into(), host: "git.example".into(), path: None, user: None };
        let call = Call { key: "hush".into(), request: Request::Credential(Action::Get, asked) };
        let printed =
            format!("{call:?} {:?} {:?}", Reply::Text("hush".into()), Reply::SignIn { user: "mara".into(), token: "hush".into() });
        assert!(!printed.contains("hush"), "{printed}");
    }

    #[test]
    fn what_is_too_long_is_neither_sent_nor_read() {
        assert!(Reply::Text("x".repeat(LONGEST).into()).write().is_none());
        assert!(receive(&mut &u32::MAX.to_le_bytes()[..]).is_err());
        assert!(Reply::Text("x".repeat(LONGEST - 12).into()).write().is_some());
    }

    #[test]
    fn another_version_is_not_answered() {
        let message = message(&[Some(b"2"), Some(b"key"), Some(b"prompt"), Some(b"?"), None, None]).unwrap();
        assert!(Call::read(&message[4..]).is_none());
    }

    #[tokio::test]
    async fn a_message_that_breaks_off_is_an_error() {
        let message = Reply::Text("abc".into()).write().unwrap();
        for end in 0..message.len() {
            assert!(receive(&mut &message[..end]).is_err());
            assert!(hear(&mut &message[..end]).await.is_err());
        }
        assert_eq!(*hear(&mut &message[..]).await.unwrap(), message[4..]);
    }

    proptest! {
        #[test]
        fn a_call_arrives_as_it_was_sent(
            text in proptest::collection::vec(any::<u8>(), 0..80),
            hint in proptest::option::of(".{0,9}"),
            asker in proptest::option::of(any::<u32>()),
            words in (".{0,9}", ".{0,20}", proptest::option::of(".{0,20}"), proptest::option::of(".{0,20}")),
        ) {
            let (protocol, host, path, user) = words;
            for request in [
                Request::Prompt(Prompt { text: text.clone(), hint: hint.clone(), asker }),
                Request::Credential(Action::Erase, Asked { protocol, host, path, user }),
            ] {
                let read = round(&Call { key: "key".into(), request: request.clone() });
                prop_assert_eq!(read.key.expose_secret(), "key");
                prop_assert_eq!(read.request, request);
            }
        }

        #[test]
        fn nothing_that_arrives_makes_it_panic(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = (Call::read(&bytes), Reply::read(&bytes), receive(&mut &bytes[..]));
        }
    }
}
