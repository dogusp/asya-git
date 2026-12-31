//! Commits.

use std::time::SystemTime;

use crate::{ObjectId, TagName};

/// Who made something.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Person {
    /// The name.
    pub name: String,
    /// The address.
    pub email: String,
}

/// Who and when.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Signature {
    /// Who.
    pub person: Person,
    /// When.
    pub time: SystemTime,
    /// Minutes east of Greenwich where it was written.
    pub offset: i16,
}

/// What Git says about the signature of a commit.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum SignatureState {
    /// There is none.
    None,
    /// Good, by a key that is trusted.
    Good,
    /// Good, by a key nobody vouched for.
    Unknown,
    /// Not good.
    Bad,
    /// It can't be checked: no key, or no program for it.
    Unchecked,
}

/// A commit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Commit {
    /// Its id.
    pub id: ObjectId,
    /// The ones before it. None for the first, several for a merge.
    pub parents: Vec<ObjectId>,
    /// The first line of its message.
    pub summary: String,
    /// The rest, without the lines about co-authors.
    pub body: String,
    /// Who wrote it.
    pub author: Signature,
    /// Who put it into the history.
    pub committer: Signature,
    /// Who else wrote it, from `Co-authored-by`.
    pub co_authors: Vec<Person>,
    /// The tags that stand at it.
    pub tags: Vec<TagName>,
}

impl Commit {
    /// Whether it joins several lines of history.
    #[must_use]
    pub fn is_merge(&self) -> bool {
        self.parents.len() > 1
    }
}

/// The message of a commit that is about to be made.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct CommitText {
    /// The first line.
    pub summary: String,
    /// The rest.
    pub description: String,
    /// Who else wrote it.
    pub co_authors: Vec<Person>,
}

impl CommitText {
    /// The whole message as Git gets it. A line break in the summary becomes a space, and in a co-author a break or `<>` is taken out, so that nobody
    /// can write a line of their own under somebody's name.
    #[must_use]
    pub fn message(&self) -> String {
        let one_line = |text: &str| text.split_whitespace().collect::<Vec<_>>().join(" ");
        let mut out = self.summary.replace(['\r', '\n'], " ").trim().to_owned();
        let description = self.description.replace("\r\n", "\n");
        let description = description.trim();
        if !description.is_empty() {
            out.push_str("\n\n");
            out.push_str(description);
        }
        if !self.co_authors.is_empty() {
            // Lines about people stand in one block at the end; one that is there already is continued.
            out.push_str(if ends_with_trailers(description) { "\n" } else { "\n\n" });
            let lines: Vec<_> = self
                .co_authors
                .iter()
                .map(|person| {
                    let clean = |text: &str| one_line(&text.replace(['<', '>'], ""));
                    format!("Co-authored-by: {} <{}>", clean(&person.name), clean(&person.email))
                })
                .collect();
            out.push_str(&lines.join("\n"));
        }
        out.push('\n');
        out
    }
}

/// Whether the last paragraph is made of lines like `Signed-off-by: …` only.
fn ends_with_trailers(text: &str) -> bool {
    let Some(last) = text.rsplit("\n\n").next().filter(|last| !last.is_empty()) else { return false };
    last.lines().all(|line| {
        line.split_once(": ").is_some_and(|(key, value)| {
            !value.is_empty() && key.contains('-') && key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn person(name: &str, email: &str) -> Person {
        Person { name: name.into(), email: email.into() }
    }

    fn text(summary: &str, description: &str, co_authors: Vec<Person>) -> String {
        CommitText { summary: summary.into(), description: description.into(), co_authors }.message()
    }

    #[test]
    fn a_message_is_put_together() {
        assert_eq!(text("Fold", "", vec![]), "Fold\n");
        assert_eq!(text(" Fold ", "Why.\r\nMore.\n\n", vec![]), "Fold\n\nWhy.\nMore.\n");
        assert_eq!(text("Fold", "", vec![person("Mara", "mara@boats.example")]), "Fold\n\nCo-authored-by: Mara <mara@boats.example>\n");
    }

    #[test]
    fn lines_about_people_stay_together() {
        assert_eq!(
            text("Fold", "Why.\n\nSigned-off-by: A <a@b.example>", vec![person("M", "m@b.example")]),
            "Fold\n\nWhy.\n\nSigned-off-by: A <a@b.example>\nCo-authored-by: M <m@b.example>\n"
        );
        assert_eq!(text("Fold", "Note: this", vec![person("M", "m@b.example")]), "Fold\n\nNote: this\n\nCo-authored-by: M <m@b.example>\n");
    }

    #[test]
    fn nobody_writes_a_line_of_their_own() {
        assert_eq!(
            text("Fold\nSigned-off-by: X", "", vec![person("M\nSigned-off-by: Y <y@y.example>", "m@b.example>\nz")]),
            "Fold Signed-off-by: X\n\nCo-authored-by: M Signed-off-by: Y y@y.example <m@b.example z>\n"
        );
    }
}
