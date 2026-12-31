//! Colours for the languages people write most. The crate's documentation says why they are found this way.

mod languages;
mod lexer;

use std::ops::Range;

use asya_for_git_model::{LineKind, RepoPath};

pub use lexer::LexState;

/// What a part of a line is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Class {
    /// A word of the language; in markup the name of an element, in data files a key.
    Keyword,
    /// A text or a character.
    String,
    /// A number.
    Number,
    /// A type; in markup the name of an attribute.
    Type,
    /// A comment.
    Comment,
}

/// A part of the decoded text of a line that has a colour.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Coloured {
    /// Where.
    pub range: Range<usize>,
    /// What it is.
    pub class: Class,
}

/// A language, or a family that is coloured the same.
#[derive(Debug)]
pub struct Language {
    /// Its name.
    pub name: &'static str,
    extensions: &'static [&'static str],
    files: &'static [&'static str],
    grammar: lexer::Grammar,
}

impl Language {
    /// The language of a file by its name. None if it isn't known; then nothing has a colour.
    #[must_use]
    pub fn of(path: &RepoPath) -> Option<&'static Self> {
        let name = path.file_name();
        let extension = path.extension();
        languages::ALL.iter().find(|language| language.files.contains(&name.as_str())).or_else(|| {
            let extension = extension.as_deref()?;
            languages::ALL.iter().find(|language| language.extensions.contains(&extension))
        })
    }

    /// Colours one line, given what was open at its start. Gives what is open at its end.
    ///
    /// The time it takes grows with the length of the line and no faster, whatever is in it.
    #[must_use]
    pub fn colour(&self, line: &str, state: LexState) -> (Vec<Coloured>, LexState) {
        lexer::line(&self.grammar, line, state)
    }
}

/// Colours the lines of a diff one after the other. A comment can be open in one of the two files only, so each has its own state.
#[derive(Debug, Clone, Copy)]
pub struct Painter {
    language: &'static Language,
    old: LexState,
    new: LexState,
}

impl Painter {
    /// Starts at a place where nothing is open: the start of the file, or that of a hunk if what is above it is not known.
    #[must_use]
    pub fn new(language: &'static Language) -> Self {
        Self::at(language, LexState::default(), LexState::default())
    }

    /// Starts with what is open in both files above the first line.
    #[must_use]
    pub fn at(language: &'static Language, old: LexState, new: LexState) -> Self {
        Self { language, old, new }
    }

    /// Colours the next line.
    pub fn line(&mut self, kind: LineKind, text: &str) -> Vec<Coloured> {
        match kind {
            LineKind::Deleted => {
                let (coloured, state) = self.language.colour(text, self.old);
                self.old = state;
                coloured
            }
            LineKind::Added => {
                let (coloured, state) = self.language.colour(text, self.new);
                self.new = state;
                coloured
            }
            LineKind::Context => {
                let same = self.old == self.new;
                let (coloured, state) = self.language.colour(text, self.new);
                self.old = if same { state } else { self.language.colour(text, self.old).1 };
                self.new = state;
                coloured
            }
        }
    }
}

#[cfg(test)]
mod tests;
