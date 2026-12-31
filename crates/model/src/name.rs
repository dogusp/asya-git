//! Names of refs, branches, tags and remotes, and what a command may be asked about.

use std::{ffi::OsString, fmt};

use crate::{
    ObjectId,
    bytes::{NotOnThisSystem, shown, to_os_string},
};

/// Why a name is refused. The rules are those of `git check-ref-format`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum NameError {
    /// Nothing was given, or nothing stands between two slashes.
    #[error("a part of the name is empty")]
    Empty,
    /// It starts with `-`, which a program would take for an option.
    #[error("the name can't start with a hyphen")]
    Hyphen,
    /// A part starts or the name ends with a dot, or two stand together.
    #[error("a dot can't stand there")]
    Dot,
    /// A part ends with `.lock`.
    #[error("the name can't end with .lock")]
    Lock,
    /// It has a character Git does not allow.
    #[error("the name can't have {0:?} in it")]
    Character(char),
    /// It is a word with a meaning of its own, such as `HEAD` or `@`.
    #[error("Git uses this name itself")]
    Reserved,
    /// It is not a full name, which starts with `refs/`.
    #[error("not a full name of a ref")]
    NotFull,
}

fn check(name: &[u8]) -> Result<(), NameError> {
    if name.is_empty() {
        return Err(NameError::Empty);
    }
    if name == b"@" {
        return Err(NameError::Reserved);
    }
    for &byte in name {
        if byte < 0x20 || byte == 0x7f || b" ~^:?*[\\".contains(&byte) {
            return Err(NameError::Character(char::from(byte)));
        }
    }
    if name.windows(2).any(|pair| pair == b"@{") {
        return Err(NameError::Character('{'));
    }
    if name.ends_with(b".") || name.windows(2).any(|pair| pair == b"..") {
        return Err(NameError::Dot);
    }
    for part in name.split(|&b| b == b'/') {
        if part.is_empty() {
            return Err(NameError::Empty);
        }
        if part.starts_with(b".") {
            return Err(NameError::Dot);
        }
        if part.ends_with(b".lock") {
            return Err(NameError::Lock);
        }
    }
    Ok(())
}

macro_rules! name {
    ($(#[$doc:meta])* $type:ident) => {
        $(#[$doc])*
        #[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $type(Box<[u8]>);

        impl $type {
            /// The bytes, as Git holds them.
            #[must_use]
            pub fn as_bytes(&self) -> &[u8] {
                &self.0
            }

            /// As an argument for `git`. It can't be taken for an option.
            ///
            /// # Errors
            /// On Windows, if it is not Unicode.
            pub fn to_argument(&self) -> Result<OsString, NotOnThisSystem> {
                to_os_string(&self.0)
            }
        }

        impl fmt::Display for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&shown(&self.0))
            }
        }

        impl fmt::Debug for $type {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!(stringify!($type), "({})"), self)
            }
        }
    };
}

name! {
    /// The full name of a ref: `refs/heads/main`, `refs/remotes/origin/main`, `refs/tags/v1`.
    RefName
}
name! {
    /// The name of a branch without `refs/heads/`.
    BranchName
}
name! {
    /// The name of a tag without `refs/tags/`.
    TagName
}
name! {
    /// The name of a remote, such as `origin`.
    RemoteName
}

impl RefName {
    /// Takes a full name.
    ///
    /// # Errors
    /// If it does not start with `refs/` or is no name of a ref.
    pub fn new(name: impl Into<Vec<u8>>) -> Result<Self, NameError> {
        let name = name.into();
        if !name.starts_with(b"refs/") {
            return Err(NameError::NotFull);
        }
        check(&name)?;
        Ok(Self(name.into_boxed_slice()))
    }

    /// The branch it is, if it is one of this repository's own.
    #[must_use]
    pub fn branch(&self) -> Option<BranchName> {
        BranchName::new(self.0.strip_prefix(b"refs/heads/")?).ok()
    }

    /// The tag it is.
    #[must_use]
    pub fn tag(&self) -> Option<TagName> {
        TagName::new(self.0.strip_prefix(b"refs/tags/")?).ok()
    }

    /// The branch at `remote` that it follows.
    #[must_use]
    pub fn branch_at(&self, remote: &RemoteName) -> Option<BranchName> {
        let rest = self.0.strip_prefix(b"refs/remotes/")?;
        let rest = rest.strip_prefix(remote.as_bytes())?.strip_prefix(b"/")?;
        BranchName::new(rest).ok()
    }
}

impl BranchName {
    /// Takes the name of a branch.
    ///
    /// # Errors
    /// If Git would not take it.
    pub fn new(name: impl Into<Vec<u8>>) -> Result<Self, NameError> {
        let name = name.into();
        if name.first() == Some(&b'-') {
            return Err(NameError::Hyphen);
        }
        if name == b"HEAD" {
            return Err(NameError::Reserved);
        }
        check(&name)?;
        Ok(Self(name.into_boxed_slice()))
    }

    /// The nearest name Git takes for what somebody typed: spaces and what is not allowed become hyphens. None if nothing is left.
    #[must_use]
    pub fn suggested(typed: &str) -> Option<Self> {
        let mut out = String::with_capacity(typed.len());
        for c in typed.trim().chars() {
            let bad = c.is_control() || c.is_whitespace() || " ~^:?*[\\".contains(c) || (c == '{' && out.ends_with('@'));
            let c = if bad { '-' } else { c };
            // One hyphen for a run of them, one slash, never two dots.
            if (c == '-' && (bad && out.ends_with('-')))
                || (c == '/' && (out.is_empty() || out.ends_with('/')))
                || (c == '.' && (out.is_empty() || out.ends_with(['.', '/'])))
                || (c == '-' && out.is_empty())
            {
                continue;
            }
            out.push(c);
        }
        loop {
            let shorter = out.trim_end_matches(['.', '/', '-']);
            let shorter = shorter.strip_suffix(".lock").unwrap_or(shorter);
            if shorter.len() == out.len() {
                break;
            }
            out.truncate(shorter.len());
        }
        let out = out.replace(".lock/", "-lock/");
        Self::new(out).ok()
    }

    /// Its full name.
    #[must_use]
    pub fn to_ref(&self) -> RefName {
        RefName([b"refs/heads/", &*self.0].concat().into_boxed_slice())
    }

    /// The full name of the ref that follows it at `remote`.
    #[must_use]
    pub fn to_ref_at(&self, remote: &RemoteName) -> RefName {
        RefName([b"refs/remotes/", &*remote.0, b"/", &*self.0].concat().into_boxed_slice())
    }
}

impl TagName {
    /// Takes the name of a tag.
    ///
    /// # Errors
    /// If Git would not take it.
    pub fn new(name: impl Into<Vec<u8>>) -> Result<Self, NameError> {
        let name = name.into();
        if name.first() == Some(&b'-') {
            return Err(NameError::Hyphen);
        }
        check(&name)?;
        Ok(Self(name.into_boxed_slice()))
    }

    /// Its full name.
    #[must_use]
    pub fn to_ref(&self) -> RefName {
        RefName([b"refs/tags/", &*self.0].concat().into_boxed_slice())
    }
}

impl RemoteName {
    /// Takes the name of a remote.
    ///
    /// # Errors
    /// If Git would not take it.
    pub fn new(name: impl Into<Vec<u8>>) -> Result<Self, NameError> {
        let name = name.into();
        if name.first() == Some(&b'-') {
            return Err(NameError::Hyphen);
        }
        check(&name)?;
        Ok(Self(name.into_boxed_slice()))
    }

    /// The name nearly every repository uses.
    #[must_use]
    pub fn origin() -> Self {
        Self(Box::from(*b"origin"))
    }
}

/// What a command is asked about. It is made of checked parts only, never of text somebody typed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Revision {
    /// What is checked out.
    Head,
    /// An object.
    Object(ObjectId),
    /// A ref by its full name.
    Ref(RefName),
    /// A parent of a commit; the first one is number 1.
    Parent(ObjectId, u8),
    /// The tree of a commit.
    Tree(ObjectId),
    /// The commit where two lines of history parted, up to a second one: what `a...b` means to `diff`.
    Since(Box<Revision>, Box<Revision>),
    /// The commits of the second that the first does not have: `a..b`.
    Range(Box<Revision>, Box<Revision>),
}

impl Revision {
    /// As an argument for `git`. It can't be taken for an option.
    ///
    /// # Errors
    /// On Windows, if a name in it is not Unicode.
    pub fn to_argument(&self) -> Result<OsString, NotOnThisSystem> {
        Ok(match self {
            Self::Head => "HEAD".into(),
            Self::Object(id) => id.as_str().into(),
            Self::Ref(name) => name.to_argument()?,
            Self::Parent(id, number) => format!("{id}^{number}").into(),
            Self::Tree(id) => format!("{id}^{{tree}}").into(),
            Self::Since(from, to) => joined(from, "...", to)?,
            Self::Range(from, to) => joined(from, "..", to)?,
        })
    }
}

fn joined(from: &Revision, dots: &str, to: &Revision) -> Result<OsString, NotOnThisSystem> {
    let mut out = from.to_argument()?;
    out.push(dots);
    out.push(to.to_argument()?);
    Ok(out)
}

impl From<ObjectId> for Revision {
    fn from(id: ObjectId) -> Self {
        Self::Object(id)
    }
}

impl From<RefName> for Revision {
    fn from(name: RefName) -> Self {
        Self::Ref(name)
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn ordinary_names_are_taken() {
        for name in ["main", "feature/long-bow", "v1.0", "ağaç", "a@b", "x.lockd"] {
            assert!(BranchName::new(name).is_ok(), "{name}");
        }
    }

    #[test]
    fn names_git_refuses_are_refused() {
        for (name, error) in [
            ("", NameError::Empty),
            ("a//b", NameError::Empty),
            ("/a", NameError::Empty),
            ("a/", NameError::Empty),
            ("--upload-pack=evil", NameError::Hyphen),
            ("a..b", NameError::Dot),
            (".a", NameError::Dot),
            ("a/.b", NameError::Dot),
            ("a.", NameError::Dot),
            ("a.lock", NameError::Lock),
            ("a.lock/b", NameError::Lock),
            ("a b", NameError::Character(' ')),
            ("a:b", NameError::Character(':')),
            ("a@{1}", NameError::Character('{')),
            ("a\nb", NameError::Character('\n')),
            ("@", NameError::Reserved),
            ("HEAD", NameError::Reserved),
        ] {
            assert_eq!(BranchName::new(name), Err(error), "{name:?}");
        }
        assert_eq!(RefName::new("main"), Err(NameError::NotFull));
        assert_eq!(RemoteName::new("-o"), Err(NameError::Hyphen));
        assert_eq!(TagName::new("-d"), Err(NameError::Hyphen));
    }

    #[test]
    fn refs_say_what_they_are() {
        let origin = RemoteName::origin();
        let far = RefName::new("refs/remotes/origin/feature/x").unwrap();
        assert_eq!(far.branch_at(&origin), Some(BranchName::new("feature/x").unwrap()));
        assert_eq!(far.branch_at(&RemoteName::new("orig").unwrap()), None);
        assert_eq!(far.branch(), None);
        let main = BranchName::new("main").unwrap();
        assert_eq!(main.to_ref().branch(), Some(main.clone()));
        assert_eq!(main.to_ref_at(&origin).as_bytes(), b"refs/remotes/origin/main");
        assert_eq!(RefName::new("refs/tags/v1").unwrap().tag(), Some(TagName::new("v1").unwrap()));
    }

    #[test]
    fn typed_names_become_ones_git_takes() {
        for (typed, wanted) in [
            ("longer bow", "longer-bow"),
            ("  fix: the  sail ", "fix-the-sail"),
            ("-rf", "rf"),
            ("a..b", "a.b"),
            ("/a//b/", "a/b"),
            ("wip.lock", "wip"),
            ("a.lock/b", "a-lock/b"),
            ("x@{1}", "x@-1}"),
            ("a--b", "a--b"),
        ] {
            assert_eq!(BranchName::suggested(typed).map(|n| n.to_string()).as_deref(), Some(wanted), "{typed:?}");
        }
        for typed in ["", "   ", "...", "@", "HEAD", "///"] {
            assert_eq!(BranchName::suggested(typed), None, "{typed:?}");
        }
    }

    #[test]
    fn revisions_are_written_as_git_reads_them() {
        let id = ObjectId::parse(&"a".repeat(40)).unwrap();
        let main = Revision::Ref(BranchName::new("main").unwrap().to_ref());
        assert_eq!(Revision::Parent(id.clone(), 2).to_argument().unwrap(), format!("{id}^2").as_str());
        assert_eq!(Revision::Tree(id.clone()).to_argument().unwrap(), format!("{id}^{{tree}}").as_str());
        let range = Revision::Range(Box::new(main.clone()), Box::new(Revision::Head));
        assert_eq!(range.to_argument().unwrap(), "refs/heads/main..HEAD");
        let since = Revision::Since(Box::new(main), Box::new(Revision::Object(id.clone())));
        assert_eq!(since.to_argument().unwrap(), format!("refs/heads/main...{id}").as_str());
    }

    proptest! {
        #[test]
        fn no_name_is_ever_an_option(bytes in proptest::collection::vec(any::<u8>(), 0..24)) {
            for name in [
                BranchName::new(bytes.clone()).map(|n| n.as_bytes().to_vec()),
                TagName::new(bytes.clone()).map(|n| n.as_bytes().to_vec()),
                RemoteName::new(bytes.clone()).map(|n| n.as_bytes().to_vec()),
                RefName::new(bytes.clone()).map(|n| n.as_bytes().to_vec()),
            ].into_iter().flatten() {
                prop_assert_ne!(name[0], b'-');
                prop_assert!(!name.contains(&0));
            }
        }

        #[test]
        fn whatever_is_typed_gives_a_good_name_or_none(typed in ".{0,40}") {
            if let Some(name) = BranchName::suggested(&typed) {
                prop_assert_eq!(BranchName::new(name.as_bytes()), Ok(name));
            }
        }
    }
}
