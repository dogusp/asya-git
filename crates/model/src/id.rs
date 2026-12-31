//! Ids of Git's objects.

use std::fmt;

use serde::{Deserialize, Serialize};

/// The full id of a commit, tree, blob or tag: 40 hexadecimal digits with SHA-1, 64 with SHA-256.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct ObjectId(Box<str>);

/// The text is no full object id.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("not the id of a Git object")]
pub struct ObjectIdError;

impl ObjectId {
    /// Reads a full id. Shortened ones are refused: they can mean another object tomorrow.
    ///
    /// # Errors
    /// If it is not 40 or 64 hexadecimal digits.
    pub fn parse(text: &str) -> Result<Self, ObjectIdError> {
        if matches!(text.len(), 40 | 64) && text.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(text.to_ascii_lowercase().into_boxed_str()))
        } else {
            Err(ObjectIdError)
        }
    }

    /// All of it.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The first seven digits, for people.
    #[must_use]
    pub fn short(&self) -> &str {
        &self.0[..7]
    }

    /// Whether it is the id of nothing, which Git writes for "there is none".
    #[must_use]
    pub fn is_zero(&self) -> bool {
        self.0.bytes().all(|b| b == b'0')
    }
}

impl fmt::Display for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for ObjectId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "ObjectId({})", self.short())
    }
}

impl TryFrom<String> for ObjectId {
    type Error = ObjectIdError;

    fn try_from(text: String) -> Result<Self, ObjectIdError> {
        Self::parse(&text)
    }
}

impl From<ObjectId> for String {
    fn from(id: ObjectId) -> Self {
        id.0.into_string()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SHA1: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    #[test]
    fn both_lengths_are_read() {
        assert_eq!(ObjectId::parse(SHA1).unwrap().as_str(), SHA1);
        assert!(ObjectId::parse(&"a".repeat(64)).is_ok());
        assert_eq!(ObjectId::parse(SHA1).unwrap().short(), "7c41e9a");
    }

    #[test]
    fn capitals_mean_the_same() {
        assert_eq!(ObjectId::parse(&SHA1.to_uppercase()), ObjectId::parse(SHA1));
    }

    #[test]
    fn everything_else_is_refused() {
        for text in ["", "7c41e9a", "HEAD", "--all", &"g".repeat(40), &"a".repeat(41), &"é".repeat(20)] {
            assert_eq!(ObjectId::parse(text), Err(ObjectIdError), "{text}");
        }
    }

    #[test]
    fn zero_is_known() {
        assert!(ObjectId::parse(&"0".repeat(40)).unwrap().is_zero());
        assert!(!ObjectId::parse(SHA1).unwrap().is_zero());
    }

    #[test]
    fn a_damaged_one_is_not_read_from_disk() {
        assert!(serde_json::from_str::<ObjectId>("\"--upload-pack=x\"").is_err());
        let id = ObjectId::parse(SHA1).unwrap();
        assert_eq!(serde_json::from_str::<ObjectId>(&serde_json::to_string(&id).unwrap()).unwrap(), id);
    }
}
