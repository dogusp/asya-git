//! What this version of the app can't read and still gives back: fields it does not know, and entries of a list it does not understand.

use std::{
    fmt,
    ops::{Deref, DerefMut},
};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de::DeserializeOwned};
use serde_json::{Map, Value};

/// The fields of an object that this version does not know. They are written back as they were.
#[derive(Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Other(Map<String, Value>);

impl Other {
    /// How many there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.0.len()
    }

    /// Whether there are none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// Nobody knows what is in them, so a log gets only their number.
impl fmt::Debug for Other {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} unknown", self.0.len())
    }
}

/// A list in a file. An entry that can't be read does not take the others with it: it is left out here and written back as it was.
#[derive(Clone, PartialEq)]
pub struct List<T> {
    entries: Vec<T>,
    unread: Vec<Value>,
}

impl<T> List<T> {
    /// The entries that could not be read.
    pub(crate) fn unread(&self) -> &[Value] {
        &self.unread
    }
}

impl<T> Default for List<T> {
    fn default() -> Self {
        Self { entries: Vec::new(), unread: Vec::new() }
    }
}

impl<T: fmt::Debug> fmt::Debug for List<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("List").field("entries", &self.entries).field("unread", &self.unread.len()).finish()
    }
}

impl<T> Deref for List<T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Vec<T> {
        &self.entries
    }
}

impl<T> DerefMut for List<T> {
    fn deref_mut(&mut self) -> &mut Vec<T> {
        &mut self.entries
    }
}

impl<'a, T> IntoIterator for &'a List<T> {
    type Item = &'a T;
    type IntoIter = std::slice::Iter<'a, T>;

    fn into_iter(self) -> Self::IntoIter {
        self.entries.iter()
    }
}

impl<T: Serialize> Serialize for List<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        #[serde(untagged)]
        enum Either<'a, T> {
            Read(&'a T),
            Unread(&'a Value),
        }
        serializer.collect_seq(self.entries.iter().map(Either::Read).chain(self.unread.iter().map(Either::Unread)))
    }
}

impl<'de, T: DeserializeOwned> Deserialize<'de> for List<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut list = Self::default();
        for value in Vec::<Value>::deserialize(deserializer)? {
            match T::deserialize(&value) {
                Ok(entry) => list.entries.push(entry),
                Err(_) => list.unread.push(value),
            }
        }
        Ok(list)
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
    #[serde(default)]
    struct Boat {
        name: String,
        #[serde(flatten)]
        other: Other,
    }

    #[test]
    fn unknown_fields_come_back() {
        let value = json!({ "name": "Heron", "sails": { "count": 2, "colour": null }, "crew": [1, 2.5] });
        let boat: Boat = serde_json::from_value(value.clone()).unwrap();
        assert_eq!((boat.name.as_str(), boat.other.len()), ("Heron", 2));
        assert_eq!(serde_json::to_value(&boat).unwrap(), value);
    }

    #[test]
    fn an_entry_that_cant_be_read_stays_in_the_file() {
        let value = json!([{ "name": "Heron" }, { "name": 7 }, "buoy", { "name": "Tern" }]);
        let mut boats: List<Boat> = serde_json::from_value(value).unwrap();
        assert_eq!(boats.iter().map(|boat| boat.name.as_str()).collect::<Vec<_>>(), ["Heron", "Tern"]);
        boats.remove(0);
        assert_eq!(serde_json::to_value(&boats).unwrap(), json!([{ "name": "Tern" }, { "name": 7 }, "buoy"]));
    }

    #[test]
    fn a_log_gets_no_content() {
        let boat: Boat = serde_json::from_value(json!({ "name": "Heron", "secret": "abc" })).unwrap();
        assert!(!format!("{boat:?}").contains("abc"));
        let boats: List<Boat> = serde_json::from_value(json!([{ "name": 7, "secret": "abc" }])).unwrap();
        assert!(!format!("{boats:?}").contains("abc"));
    }
}
