//! Folders and names in the files. Nearly all of them are text and stand there as text. One that is no text keeps its bytes: `{ "bytes": "…" }` in
//! Base64 on Linux and macOS, `{ "wide": […] }` in UTF-16 on Windows.

use std::path::{Path, PathBuf};

use asya_for_git_model::{BranchName, TagName};
use base64::{Engine as _, engine::general_purpose::STANDARD};
use serde::{Deserialize, Deserializer, Serialize, Serializer, de::Error as _};

#[cfg(not(windows))]
#[path = "path/unix.rs"]
mod here;
#[cfg(windows)]
#[path = "path/windows.rs"]
mod here;

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Raw {
    Text(String),
    Bytes { bytes: String },
    Wide { wide: Vec<u16> },
}

impl Raw {
    fn from_bytes(bytes: &[u8]) -> Self {
        match std::str::from_utf8(bytes) {
            Ok(text) => Self::Text(text.to_owned()),
            Err(_) => Self::Bytes { bytes: STANDARD.encode(bytes) },
        }
    }

    fn into_bytes(self) -> Option<Vec<u8>> {
        match self {
            Self::Text(text) => Some(text.into_bytes()),
            Self::Bytes { bytes } => STANDARD.decode(bytes).ok(),
            Self::Wide { .. } => None,
        }
    }
}

pub(crate) fn serialize<S: Serializer>(path: &Path, serializer: S) -> Result<S::Ok, S::Error> {
    here::raw(path).serialize(serializer)
}

pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<PathBuf, D::Error> {
    here::path(Raw::deserialize(deserializer)?).ok_or_else(|| D::Error::custom("not a path of this system"))
}

/// The same for one that may be missing.
pub(crate) mod option {
    use super::{Deserialize, Deserializer, PathBuf, Raw, Serialize, Serializer, here};

    #[allow(clippy::ref_option, reason = "serde asks for this form")]
    pub(crate) fn serialize<S: Serializer>(path: &Option<PathBuf>, serializer: S) -> Result<S::Ok, S::Error> {
        path.as_deref().map(here::raw).serialize(serializer)
    }

    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<PathBuf>, D::Error> {
        use serde::de::Error as _;
        let Some(raw) = Option::<Raw>::deserialize(deserializer)? else { return Ok(None) };
        here::path(raw).map(Some).ok_or_else(|| D::Error::custom("not a path of this system"))
    }
}

/// A list of branches.
pub(crate) mod branches {
    use super::{BranchName, Deserialize, Deserializer, Raw, Serializer};

    pub(crate) fn serialize<S: Serializer>(branches: &[BranchName], serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_seq(branches.iter().map(|branch| Raw::from_bytes(branch.as_bytes())))
    }

    /// A name no branch can have is left out: this is only a list of what was used last.
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Vec<BranchName>, D::Error> {
        let names = Vec::<Raw>::deserialize(deserializer)?;
        Ok(names.into_iter().filter_map(|raw| BranchName::new(raw.into_bytes()?).ok()).collect())
    }
}

/// The name of a tag.
pub(crate) mod tag {
    use super::{Deserialize, Deserializer, Raw, Serialize, Serializer, TagName};

    pub(crate) fn serialize<S: Serializer>(tag: &TagName, serializer: S) -> Result<S::Ok, S::Error> {
        Raw::from_bytes(tag.as_bytes()).serialize(serializer)
    }

    /// A name no tag can have is refused.
    pub(crate) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<TagName, D::Error> {
        use serde::de::Error as _;
        let name = Raw::deserialize(deserializer)?.into_bytes().and_then(|bytes| TagName::new(bytes).ok());
        name.ok_or_else(|| D::Error::custom("not the name of a tag"))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{Value, json};

    use super::*;

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Tagged {
        #[serde(with = "tag")]
        name: TagName,
    }

    #[derive(Debug, PartialEq, Serialize, Deserialize)]
    struct Holder {
        #[serde(with = "super")]
        path: PathBuf,
        #[serde(with = "option", default)]
        maybe: Option<PathBuf>,
        #[serde(with = "branches", default)]
        branches: Vec<BranchName>,
    }

    fn round(holder: &Holder) -> Value {
        let value = serde_json::to_value(holder).unwrap();
        assert_eq!(&serde_json::from_value::<Holder>(value.clone()).unwrap(), holder);
        value
    }

    #[test]
    fn text_stays_text() {
        let holder = Holder { path: "/home/mara/Gemi ş".into(), maybe: None, branches: vec![BranchName::new("fix/ş").unwrap()] };
        assert_eq!(round(&holder), json!({ "path": "/home/mara/Gemi ş", "maybe": null, "branches": ["fix/ş"] }));
    }

    #[test]
    fn a_name_that_is_no_text_survives() {
        let branch = BranchName::new(b"old/\xe7am".to_vec()).unwrap();
        let holder = Holder { path: here::no_text(), maybe: Some(here::no_text()), branches: vec![branch] };
        let value = round(&holder);
        assert!(value["path"].is_object() && value["maybe"].is_object());
        assert_eq!(value["branches"], json!([{ "bytes": "b2xkL+dhbQ==" }]));
    }

    #[test]
    fn the_name_of_a_tag_comes_back_or_is_refused() {
        for (name, written) in [(&b"v1"[..], json!("v1")), (&b"\xe7am"[..], json!({ "bytes": "52Ft" }))] {
            let tagged = Tagged { name: TagName::new(name.to_vec()).unwrap() };
            let value = serde_json::to_value(&tagged).unwrap();
            assert_eq!(value, json!({ "name": written }));
            assert_eq!(serde_json::from_value::<Tagged>(value).unwrap(), tagged);
        }
        for name in [json!("--all"), json!("v 2"), json!(7), json!(null)] {
            assert!(serde_json::from_value::<Tagged>(json!({ "name": name })).is_err(), "{name}");
        }
    }

    #[test]
    fn what_is_no_path_is_refused() {
        for path in [json!(7), json!({ "bytes": "no base64!" }), json!({}), json!(null)] {
            assert!(serde_json::from_value::<Holder>(json!({ "path": path })).is_err());
        }
    }

    #[test]
    fn an_impossible_name_is_left_out() {
        let names = json!({ "path": "/a", "branches": ["-x", "main", "a..b"] });
        let holder: Holder = serde_json::from_value(names).unwrap();
        assert_eq!(holder.branches, [BranchName::new("main").unwrap()]);
    }
}
