//! What the answers of all services have in common: they may have more, less or other things in them than the documentation says.

use asya_for_git_model::{BranchName, Failure, FailureKind, Host, ObjectId, RemoteAddress};
use serde::{Deserialize, Deserializer, de::DeserializeOwned};
use serde_json::Value;

/// A list whose elements are read one by one: what can't be read is left out and counted beside it, and the others stay. `null` is an empty one.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Each<T>(pub(crate) Vec<T>, pub(crate) usize);

impl<T> Default for Each<T> {
    fn default() -> Self {
        Self(Vec::new(), 0)
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for Each<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let all = Option::<Vec<Value>>::deserialize(deserializer)?.unwrap_or_default();
        let count = all.len();
        let read = |value: Value| T::deserialize(value).inspect_err(unread).ok();
        let all: Vec<T> = all.into_iter().filter_map(read).collect();
        let lost = count - all.len();
        Ok(Self(all, lost))
    }
}

/// A list that was read page by page.
#[derive(Debug)]
pub(crate) struct Whole<T> {
    pub(crate) items: Vec<T>,
    /// It goes on after the most that is read of it, or something in it can't be read.
    pub(crate) is_partial: bool,
}

impl<T> Default for Whole<T> {
    fn default() -> Self {
        Self { items: Vec::new(), is_partial: false }
    }
}

impl<T> Whole<T> {
    /// Adds a page.
    pub(crate) fn add(&mut self, Each(items, lost): Each<T>) {
        self.items.extend(items);
        self.is_partial |= lost > 0;
    }
}

/// Notes that something was left out: only of which kind the trouble is, since the error has parts of the answer in it.
pub(crate) fn unread(error: &serde_json::Error) {
    tracing::debug!(kind = ?error.classify(), "a part of an answer can't be read and is left out");
}

/// The text of a branch, for a question. The services know no names that are not Unicode.
pub(crate) fn branch_text(branch: &BranchName) -> Result<&str, Failure> {
    std::str::from_utf8(branch.as_bytes()).map_err(|_| {
        Failure::with_details(FailureKind::NotFound, "The name of the branch is not Unicode, and the service knows no such names.")
    })
}

/// A branch in an answer. None for an empty name or one Git would not take.
pub(crate) fn branch(name: Option<&str>) -> Option<BranchName> {
    let name = name.filter(|name| !name.is_empty())?;
    BranchName::new(name.strip_prefix("refs/heads/").unwrap_or(name)).ok()
}

/// A commit in an answer.
pub(crate) fn commit(id: Option<&str>) -> Option<ObjectId> {
    ObjectId::parse(id?).ok()
}

/// The address of a repository for HTTPS: the one the service gives if it is one of this server, else the one it must have. An own server that
/// was set up in a hurry gives `http://localhost/…`.
pub(crate) fn https_address(host: &Host, given: Option<&str>, path: &str) -> Option<RemoteAddress> {
    let given = given.and_then(|given| RemoteAddress::parse(given).ok()).filter(|address| host.owns(address));
    given.or_else(|| RemoteAddress::parse(&format!("{}/{}", host.url(), crate::links::encoded(path.as_bytes(), true))).ok())
}

/// The address of a repository for SSH.
pub(crate) fn ssh_address(given: Option<&str>) -> Option<RemoteAddress> {
    RemoteAddress::parse(given?).ok().filter(|address| address.transport() == asya_for_git_model::Transport::Ssh)
}

/// What was looked for, or why it is not there.
pub(crate) fn found<T>(it: Option<T>) -> Result<T, Failure> {
    it.ok_or_else(|| Failure::new(FailureKind::NotFound))
}

/// The answer has not what it must have.
pub(crate) fn unexpected(what: &str) -> Failure {
    Failure::with_details(FailureKind::Unknown, format!("The service answered something unexpected: {what}."))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_bad_element_does_not_spoil_the_list() {
        let read = |text: &str| serde_json::from_str::<Each<u8>>(text).unwrap();
        assert_eq!(read("[1, \"two\", 3, null, 1000]"), Each(vec![1, 3], 3));
        assert_eq!(read("null"), Each::default());
        assert!(serde_json::from_str::<Each<u8>>("{\"a\":1}").is_err());
    }

    #[test]
    fn names_are_checked() {
        assert_eq!(branch(Some("refs/heads/main")).unwrap().to_string(), "main");
        for name in [None, Some(""), Some("-x"), Some("a..b"), Some("HEAD")] {
            assert_eq!(branch(name), None);
        }
        assert_eq!(commit(Some("abc")), None);
        assert!(branch_text(&BranchName::new(vec![0xff]).unwrap()).is_err());
    }

    #[test]
    fn a_sign_in_is_never_led_elsewhere_by_an_address() {
        let host = Host::parse("git.example/gitlab").unwrap();
        let address = |given| https_address(&host, given, "group/a b.git").unwrap().to_git();
        assert_eq!(address(Some("https://git.example/gitlab/group/x.git")), "https://git.example/gitlab/group/x.git");
        for given in [None, Some("http://localhost/group/x.git"), Some("https://evil.example/x/y.git"), Some("--upload-pack=x")] {
            assert_eq!(address(given), "https://git.example/gitlab/group/a%20b.git");
        }
        assert!(ssh_address(Some("git@git.example:a/b.git")).is_some());
        for given in [None, Some("https://git.example/a/b"), Some("ext::sh -c x"), Some("-oProxyCommand=x:y")] {
            assert_eq!(ssh_address(given), None);
        }
    }
}
