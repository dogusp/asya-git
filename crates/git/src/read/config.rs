//! The configuration.

use std::{ffi::OsString, fmt};

use asya_for_git_model::{Failure, NotOnThisSystem};

use crate::{
    Git, Repository,
    bytes::{self, Malformed},
    run::{Argument, Command},
};

/// Where a setting stands. The later ones count more.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Scope {
    /// For all users of this computer.
    System,
    /// For this user.
    Global,
    /// In the repository.
    Local,
    /// In one worktree.
    Worktree,
    /// In the environment of this app.
    Command,
}

impl Scope {
    pub(crate) fn parse(word: &[u8]) -> Option<Self> {
        Some(match word {
            // Apple's Git has a file of its own beside the program, read before all others, and gives its place no name. Git itself lists nothing as "unknown".
            b"system" | b"unknown" => Self::System,
            b"global" => Self::Global,
            b"local" => Self::Local,
            b"worktree" => Self::Worktree,
            b"command" => Self::Command,
            _ => return None,
        })
    }
}

/// The name of a setting: `user.name`, `remote.origin.url`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ConfigKey(String);

/// This is no name of a setting.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("this is not the name of a setting of Git")]
pub struct ConfigKeyError;

impl ConfigKey {
    /// Takes a name: a section and a name of letters, digits and hyphens, and anything but a line break between them.
    ///
    /// # Errors
    /// If Git would not take it.
    pub fn new(key: impl Into<String>) -> Result<Self, ConfigKeyError> {
        let key = key.into();
        let (section, rest) = key.split_once('.').ok_or(ConfigKeyError)?;
        let name = rest.rsplit_once('.').map_or(rest, |(_, name)| name);
        let plain = |word: &str| !word.is_empty() && word.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'-');
        let good = plain(section)
            && plain(name)
            && !section.starts_with('-')
            && name.starts_with(|c: char| c.is_ascii_alphabetic())
            && !key.contains(['\n', '\0']);
        if good { Ok(Self(key)) } else { Err(ConfigKeyError) }
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for ConfigKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl Argument for ConfigKey {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        Ok(self.as_str().into())
    }
}

/// The value of a setting and where it stands.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Setting {
    /// The value.
    pub value: String,
    /// Where it stands.
    pub scope: Scope,
}

/// Who commits, as far as the configuration says.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Identity {
    /// The name.
    pub name: Option<Setting>,
    /// The address.
    pub email: Option<Setting>,
}

/// One line of all the settings.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) scope: Scope,
    /// Section and name in small letters, what stands between them as it is.
    pub(crate) key: String,
    /// As it stands there; empty for one without a value.
    pub(crate) value: Vec<u8>,
}

impl Git {
    /// A setting of the user that holds for all repositories. None if it is not set.
    ///
    /// # Errors
    /// If the configuration can't be read.
    pub async fn global_setting(&self, key: &ConfigKey) -> Result<Option<String>, Failure> {
        let command = self.command("config").options(&["--global", "--includes"]);
        Ok(get(command, key).await?.map(|setting| setting.value))
    }
}

impl Repository {
    /// The value that counts in this repository, wherever it stands. None if it is not set.
    ///
    /// # Errors
    /// If the configuration can't be read.
    pub async fn setting(&self, key: &ConfigKey) -> Result<Option<Setting>, Failure> {
        get(self.command("config"), key).await
    }

    /// Name and address the next commit gets. `author.*` counts more than `user.*`, as in Git.
    ///
    /// # Errors
    /// If the configuration can't be read.
    pub async fn identity(&self) -> Result<Identity, Failure> {
        let answer = self.command("config").options(&["--list", "-z", "--show-scope"]).done().await?;
        Ok(identity(&parse_list(&answer.stdout)?))
    }
}

async fn get(command: Command, key: &ConfigKey) -> Result<Option<Setting>, Failure> {
    // 1: it is not set.
    let answer = command.options(&["-z", "--show-scope", "--get"]).value(key).done_with(&[0, 1]).await?;
    if answer.code == Some(1) {
        return Ok(None);
    }
    Ok(Some(parse_one(&answer.stdout)?))
}

/// `global NUL value NUL`
fn parse_one(answer: &[u8]) -> Result<Setting, Malformed> {
    let answer = answer.strip_suffix(b"\0").ok_or(Malformed("a setting was cut off"))?;
    let (scope, value) = bytes::split_once(answer, 0).ok_or(Malformed("a setting without its place"))?;
    Ok(Setting { value: bytes::text(value), scope: Scope::parse(scope).ok_or(Malformed("an unknown place of a setting"))? })
}

/// `local NUL key LF value NUL`, without LF and value for a setting that has none.
pub(crate) fn parse_list(answer: &[u8]) -> Result<Vec<Entry>, Malformed> {
    bytes::records(answer, 2)?
        .into_iter()
        .map(|record| {
            let scope = Scope::parse(record[0]).ok_or(Malformed("an unknown place of a setting"))?;
            let (key, value) = bytes::split_once(record[1], b'\n').unwrap_or((record[1], b""));
            Ok(Entry { scope, key: bytes::text(key), value: value.to_vec() })
        })
        .collect()
}

fn identity(settings: &[Entry]) -> Identity {
    let last = |key: &str| {
        let found = settings.iter().rfind(|entry| entry.key == key && !entry.value.trim_ascii().is_empty())?;
        Some(Setting { value: bytes::text(&found.value), scope: found.scope })
    };
    Identity { name: last("author.name").or_else(|| last("user.name")), email: last("author.email").or_else(|| last("user.email")) }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn names_of_settings() {
        for key in ["user.name", "remote.origin.url", "credential.https://git.example.helper", "a-b.c d.e-f"] {
            assert!(ConfigKey::new(key).is_ok(), "{key}");
        }
        for key in ["", "user", "user.", ".name", "--global.x", "user.na me", "a.b\nc.d", "user.1x", "us er.name", "a.b\0.c"] {
            assert_eq!(ConfigKey::new(key), Err(ConfigKeyError), "{key:?}");
        }
    }

    #[test]
    fn a_list_is_read() {
        let list = parse_list(b"global\0user.name\nMara\0local\0core.fsmonitor\0local\0a.b\nx\ny\0").unwrap();
        assert_eq!(
            list,
            [
                Entry { scope: Scope::Global, key: "user.name".into(), value: "Mara".into() },
                Entry { scope: Scope::Local, key: "core.fsmonitor".into(), value: Vec::new() },
                Entry { scope: Scope::Local, key: "a.b".into(), value: "x\ny".into() },
            ]
        );
        assert_eq!(parse_list(b"").unwrap(), []);
        for text in ["global\0", "elsewhere\0a.b\nc\0", "global\0a.b\nc"] {
            assert!(parse_list(text.as_bytes()).is_err(), "{text:?}");
        }
    }

    #[test]
    fn one_is_read() {
        assert_eq!(parse_one(b"local\0a\nb\0"), Ok(Setting { value: "a\nb".into(), scope: Scope::Local }));
        assert_eq!(parse_one(b"unknown\0main\0"), Ok(Setting { value: "main".into(), scope: Scope::System }), "Apple's Git");
        assert!(parse_one(b"a").is_err() && parse_one(b"").is_err());
    }

    #[test]
    fn the_author_counts_more_than_the_user() {
        let entry = |scope, key: &str, value: &str| Entry { scope, key: key.into(), value: value.into() };
        let who = identity(&[
            entry(Scope::Global, "user.name", "Mara"),
            entry(Scope::Global, "user.email", "mara@boats.example"),
            entry(Scope::Local, "user.email", "mara@work.example"),
            entry(Scope::Global, "author.name", "M."),
        ]);
        assert_eq!(who.name, Some(Setting { value: "M.".into(), scope: Scope::Global }));
        assert_eq!(who.email, Some(Setting { value: "mara@work.example".into(), scope: Scope::Local }));
        assert_eq!(identity(&[entry(Scope::Global, "user.name", " ")]), Identity::default());
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(prop_oneof![Just(0), Just(b'\n'), any::<u8>()], 0..80)) {
            let _ = (parse_list(&bytes), parse_one(&bytes));
        }

        #[test]
        fn no_name_is_an_option(key in "[-a-z.=]{0,12}") {
            if let Ok(key) = ConfigKey::new(key) {
                prop_assert!(!key.as_str().starts_with('-'));
            }
        }
    }
}
