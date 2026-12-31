//! The one loop that colours every language by its table.

use super::{Class, Coloured};

/// How a text is written.
#[derive(Debug, Clone, Copy)]
pub(super) struct Quote {
    pub(super) open: &'static str,
    pub(super) close: &'static str,
    /// A backslash takes the meaning of the next character.
    pub(super) escapes: bool,
    /// It can go over several lines.
    pub(super) lines: bool,
    /// It holds one character, since the sign has another meaning too (`'a` in Rust).
    pub(super) single: bool,
}

/// What the loop has to know of a language.
#[derive(Debug, Clone, Copy)]
#[allow(clippy::struct_excessive_bools, reason = "a table of what a language has and has not")]
pub(super) struct Grammar {
    /// Comments to the end of the line.
    pub(super) line_comments: &'static [&'static str],
    /// Such a comment starts only at the start of a word, as in a shell (`$#` is none).
    pub(super) comment_needs_space: bool,
    /// Comments with an end.
    pub(super) block: Option<(&'static str, &'static str)>,
    /// They can be inside each other.
    pub(super) nested: bool,
    /// The longer sign before the shorter one that it starts with.
    pub(super) quotes: &'static [Quote],
    /// A quote right after a word is an apostrophe.
    pub(super) apostrophes: bool,
    /// Rust's `r#"…"#`.
    pub(super) raw: bool,
    pub(super) keywords: &'static [&'static str],
    pub(super) types: &'static [&'static str],
    /// `SELECT` and `select` are the same. The tables have small letters then.
    pub(super) ignore_case: bool,
    /// `Name` is a type.
    pub(super) capital_types: bool,
    /// Characters of words besides letters, digits and `_`.
    pub(super) word: &'static str,
    /// The first word of a line before this sign is a key.
    pub(super) key: Option<char>,
    /// `#include` and the like.
    pub(super) directives: bool,
    /// Elements in `<` and `>`.
    pub(super) markup: bool,
}

impl Grammar {
    pub(super) const PLAIN: Self = Self {
        line_comments: &[],
        comment_needs_space: false,
        block: None,
        nested: false,
        quotes: &[],
        apostrophes: false,
        raw: false,
        keywords: &[],
        types: &[],
        ignore_case: false,
        capital_types: false,
        word: "",
        key: None,
        directives: false,
        markup: false,
    };
}

/// What is open at the end of a line: nothing, a comment or a text. It belongs to the language it came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct LexState(Inside);

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
enum Inside {
    #[default]
    Code,
    /// How many comments are open.
    Comment(u32),
    /// The place of the quote in the table, and whether it is in an element of markup.
    Quote(usize, bool),
    /// How many `#` close it.
    Raw(usize),
    /// Between `<` and `>`.
    Element,
}

pub(super) fn line(grammar: &Grammar, text: &str, state: LexState) -> (Vec<Coloured>, LexState) {
    let mut lexer = Lexer { grammar, text, at: 0, inside: state.0, first_in_line: true, out: Vec::new() };
    while lexer.at < text.len() {
        let start = lexer.at;
        match lexer.inside {
            Inside::Code if grammar.markup => lexer.markup(),
            Inside::Code => lexer.code(),
            Inside::Comment(depth) => lexer.comment(start, depth),
            Inside::Quote(index, _) => lexer.quote(start, index),
            Inside::Raw(signs) => lexer.raw(start, signs),
            Inside::Element => lexer.element(),
        }
    }
    // A text that can't go on in the next line ends here, also when nobody closed it.
    if let Inside::Quote(index, in_element) = lexer.inside
        && !grammar.quotes.get(index).is_some_and(|quote| quote.lines)
    {
        lexer.inside = if in_element { Inside::Element } else { Inside::Code };
    }
    (lexer.out, LexState(lexer.inside))
}

struct Lexer<'a> {
    grammar: &'a Grammar,
    text: &'a str,
    at: usize,
    inside: Inside,
    /// Nothing but white space, `-` and `[` was before. Kept rather than looked up, so that a line is never read twice.
    first_in_line: bool,
    out: Vec<Coloured>,
}

impl<'a> Lexer<'a> {
    fn rest(&self) -> &'a str {
        &self.text[self.at..]
    }

    fn add(&mut self, start: usize, class: Class) {
        match self.out.last_mut() {
            Some(last) if last.class == class && last.range.end == start => last.range.end = self.at,
            _ if start < self.at => self.out.push(Coloured { range: start..self.at, class }),
            _ => {}
        }
    }

    fn skip(&mut self) {
        self.at += self.rest().chars().next().map_or(0, char::len_utf8);
    }

    /// Takes characters as long as they fit.
    fn take_while(&mut self, fits: impl Fn(char) -> bool) -> &'a str {
        let rest = self.rest();
        let word = &rest[..rest.find(|c: char| !fits(c)).unwrap_or(rest.len())];
        self.at += word.len();
        word
    }

    fn is_word(&self, c: char) -> bool {
        c == '_' || c.is_alphanumeric() || self.grammar.word.contains(c)
    }

    fn after_word(&self) -> bool {
        self.text[..self.at].chars().next_back().is_some_and(|c| self.is_word(c))
    }

    fn code(&mut self) {
        let grammar = self.grammar;
        let start = self.at;
        let rest = self.rest();
        let Some(first) = rest.chars().next() else { return };
        if first.is_whitespace() {
            self.at += first.len_utf8();
            return;
        }
        let first_in_line = self.first_in_line;
        self.first_in_line &= matches!(first, '-' | '[');
        // Before the comments of one line: in Lua `--[[` starts with `--`.
        if let Some((open, _)) = grammar.block
            && rest.starts_with(open)
        {
            self.at += open.len();
            self.comment(start, 1);
            return;
        }
        let comment = grammar.line_comments.iter().any(|sign| rest.starts_with(sign));
        if comment && (!grammar.comment_needs_space || self.text[..start].chars().next_back().is_none_or(char::is_whitespace)) {
            self.at = self.text.len();
            self.add(start, Class::Comment);
            return;
        }
        if grammar.raw
            && let Some(signs) = raw_start(rest)
        {
            self.at += rest.find('"').map_or(0, |quote| quote + 1);
            self.raw(start, signs);
            return;
        }
        if self.open_quote(false) {
            return;
        }
        if first.is_ascii_digit() {
            self.number();
        } else if grammar.directives && first == '#' && first_in_line {
            self.at += 1;
            self.take_while(char::is_whitespace);
            self.take_while(|c| c.is_ascii_alphabetic());
            self.add(start, Class::Keyword);
        } else if self.is_word(first) {
            self.word(first_in_line);
        } else {
            self.skip();
        }
    }

    fn number(&mut self) {
        let start = self.at;
        let bytes = self.text.as_bytes();
        let hexadecimal = self.rest().starts_with("0x") || self.rest().starts_with("0X");
        while let Some(&byte) = bytes.get(self.at) {
            let next_is_digit = bytes.get(self.at + 1).is_some_and(u8::is_ascii_digit);
            let exponent = !hexadecimal && self.at > start && matches!(bytes[self.at - 1], b'e' | b'E');
            let goes_on = byte.is_ascii_alphanumeric()
                || byte == b'_'
                || (byte == b'.' && next_is_digit)
                || (matches!(byte, b'+' | b'-') && exponent && next_is_digit);
            if !goes_on {
                break;
            }
            self.at += 1;
        }
        self.add(start, Class::Number);
    }

    fn word(&mut self, first_in_line: bool) {
        let grammar = self.grammar;
        let start = self.at;
        let characters = grammar.word;
        let word = self.take_while(|c| c == '_' || c.is_alphanumeric() || characters.contains(c));
        let is_key = first_in_line && grammar.key.is_some_and(|sign| self.rest().trim_start().starts_with(sign));
        let small;
        let known = if grammar.ignore_case {
            small = word.to_lowercase();
            small.as_str()
        } else {
            word
        };
        if is_key || grammar.keywords.contains(&known) {
            self.add(start, Class::Keyword);
        } else if grammar.types.contains(&known) || (grammar.capital_types && looks_like_type(word)) {
            self.add(start, Class::Type);
        }
    }

    /// Opens a text if one starts here.
    fn open_quote(&mut self, in_element: bool) -> bool {
        let start = self.at;
        let rest = self.rest();
        let Some((index, quote)) = self.grammar.quotes.iter().enumerate().find(|(_, quote)| rest.starts_with(quote.open)) else {
            return false;
        };
        if self.grammar.apostrophes && !in_element && self.after_word() {
            return false;
        }
        if quote.single {
            let mut after = rest[quote.open.len()..].chars();
            let first = after.next();
            if first != Some('\\') && !after.as_str().starts_with(quote.close) {
                // A lifetime or a label: the word after it is none of the language.
                self.at += quote.open.len();
                self.take_while(|c| c == '_' || c.is_alphanumeric());
                return true;
            }
        }
        self.at += quote.open.len();
        self.inside = Inside::Quote(index, in_element);
        self.quote(start, index);
        true
    }

    fn quote(&mut self, start: usize, index: usize) {
        let Some(quote) = self.grammar.quotes.get(index) else {
            self.inside = Inside::Code;
            return;
        };
        let bytes = self.text.as_bytes();
        while self.at < bytes.len() {
            if quote.escapes && bytes[self.at] == b'\\' {
                self.at += 1;
                self.skip();
            } else if bytes[self.at..].starts_with(quote.close.as_bytes()) {
                self.at += quote.close.len();
                self.inside = if matches!(self.inside, Inside::Quote(_, true)) { Inside::Element } else { Inside::Code };
                break;
            } else {
                self.skip();
            }
        }
        self.add(start, Class::String);
    }

    fn raw(&mut self, start: usize, signs: usize) {
        self.inside = Inside::Raw(signs);
        while let Some(quote) = self.rest().find('"') {
            self.at += quote + 1;
            let closing = self.rest().bytes().take(signs).take_while(|&byte| byte == b'#').count();
            self.at += closing;
            if closing == signs {
                self.inside = Inside::Code;
                self.add(start, Class::String);
                return;
            }
        }
        self.at = self.text.len();
        self.add(start, Class::String);
    }

    fn comment(&mut self, start: usize, depth: u32) {
        let Some((open, close)) = self.grammar.block else {
            self.inside = Inside::Code;
            return;
        };
        let mut depth = depth;
        while self.at < self.text.len() {
            let rest = &self.text.as_bytes()[self.at..];
            if rest.starts_with(close.as_bytes()) {
                self.at += close.len();
                depth -= 1;
                if depth == 0 {
                    break;
                }
            } else if self.grammar.nested && rest.starts_with(open.as_bytes()) {
                self.at += open.len();
                depth = depth.saturating_add(1);
            } else {
                self.skip();
            }
        }
        self.inside = if depth == 0 { Inside::Code } else { Inside::Comment(depth) };
        self.add(start, Class::Comment);
    }

    fn markup(&mut self) {
        let start = self.at;
        let rest = self.rest();
        let Some(open) = rest.find('<') else {
            self.at = self.text.len();
            return;
        };
        if open > 0 {
            self.at += open;
            return;
        }
        if let Some((sign, _)) = self.grammar.block
            && rest.starts_with(sign)
        {
            self.at += sign.len();
            self.comment(start, 1);
            return;
        }
        self.at += 1;
        if self.rest().starts_with(|c: char| c.is_alphabetic() || matches!(c, '/' | '!' | '?')) {
            self.take_while(|c| matches!(c, '/' | '!' | '?'));
            let name = self.at;
            self.take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.'));
            self.add(name, Class::Keyword);
            self.inside = Inside::Element;
        }
    }

    fn element(&mut self) {
        let start = self.at;
        if self.open_quote(true) {
            return;
        }
        if self.rest().starts_with('>') {
            self.at += 1;
            self.inside = Inside::Code;
        } else if self.take_while(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | ':' | '.' | '@')).is_empty() {
            self.skip();
        } else {
            self.add(start, Class::Type);
        }
    }
}

/// How many `#` stand in `r##"`, `br##"` or `cr##"`, if the text starts so.
fn raw_start(text: &str) -> Option<usize> {
    let after = text.strip_prefix(['b', 'c']).unwrap_or(text).strip_prefix('r')?;
    let signs = after.bytes().take_while(|&byte| byte == b'#').count();
    after[signs..].starts_with('"').then_some(signs)
}

/// `Name`, but not `NAME`, which is a constant.
fn looks_like_type(word: &str) -> bool {
    word.starts_with(char::is_uppercase) && (word.chars().nth(1).is_none() || word.contains(char::is_lowercase))
}
