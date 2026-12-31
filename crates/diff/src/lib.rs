//! Pure functions around diffs. Nothing here reads a file or starts a program: bytes come in, plain types go out.
//!
//! - [`parse()`] reads what `git diff --patch --full-index` writes.
//! - [`stage_patch`] and [`discard_patch`] write the patch of the chosen lines for `git apply`.
//! - [`Rows`] is the flat list the interface shows, [`ShownLine`] the text of one of them, [`changed_words`] what changed in it, [`Painter`] its
//!   colours, [`search()`] what is found in it.
//!
//! # Which text
//! A line has three forms: its bytes in the file ([`DiffLine::bytes`](asya_for_git_model::DiffLine)), the decoded text ([`Encoding::decode`]) and
//! the shown text, in which tabs are spaces and hidden characters are written out ([`ShownLine`]). Words, colours and matches are found in the
//! decoded text; [`ShownLine::span`] turns their places into places of the shown one.
//!
//! # Hidden whitespace
//! Hiding changes of whitespace is Git's own option (`--ignore-all-space`), not done here. Such a diff leaves changes out, and its context lines are
//! those of the new file only. A patch made from it could be refused or stage something nobody saw, so **lines of it must never be given to
//! [`stage_patch`] or [`discard_patch`]**: the interface offers no choice of lines while whitespace is hidden. The same holds for the
//! diffs of merges. A diff with `-U0` is refused there.
//!
//! # Why the colours have a lexer of their own
//! The interface has five classes of colour. `syntect` brings regular expressions that go back over their input, which a hostile file can make
//! slow, and a few megabytes of grammars; `tree-sitter` is C and needs a compiled grammar for each language. Tables and one loop that never goes
//! back need linear time, no dependency and one small state for each line, which is what a diff that starts in the middle of a file needs. The
//! price: what only a grammar can tell (a regular expression in JavaScript, a here-document in a shell) is not coloured as such.

mod colour;
mod names;
mod parse;
mod patch;
mod rows;
mod search;
mod text;
mod words;

pub use colour::{Class, Coloured, Language, LexState, Painter};
pub use parse::{Limits, ParseError, ParseErrorKind, parse};
pub use patch::{PatchError, discard_patch, stage_patch};
pub use rows::{Expand, Place, Row, Rows, Side, View, WholeFile};
pub use search::{Match, Matches, search};
pub use text::{Encoding, Encodings, Mark, MarkKind, ShownLine, TextOptions};
pub use words::{changed_words, paired_lines};
