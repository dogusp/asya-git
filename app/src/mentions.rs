//! What is suggested while the user writes a message (docs/DESIGN.md §3): people after `@`, issues after `#`, emoji after `:`. Nothing of it changes
//! the message before the user takes a suggestion.

use asya_for_git_model::{Issue, Mention};

use crate::shown;

/// So many are shown.
pub(crate) const MOST: usize = 8;

/// A word longer than this is none that is looked for.
const LONGEST: usize = 40;

/// `:)` and `:D` are no emoji that somebody looks for.
const SHORTEST_EMOJI: usize = 2;

/// What is looked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Person,
    Issue,
    Emoji,
}

/// A word that something can be suggested for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Wish {
    pub(crate) kind: Kind,
    /// Where its mark stands, in Qt's count of letters.
    pub(crate) from: usize,
    /// Without the mark.
    pub(crate) word: String,
}

/// A suggestion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Suggestion {
    /// What comes into the message for the mark and the word.
    pub(crate) insert: String,
    pub(crate) name: String,
    pub(crate) detail: String,
}

/// The word that ends at the cursor, if it begins with a mark. `cursor` counts as Qt does, in UTF-16.
pub(crate) fn wish(text: &str, cursor: usize) -> Option<Wish> {
    let units: Vec<u16> = text.encode_utf16().take(cursor).collect();
    let before = String::from_utf16_lossy(&units);
    let (at, mark) = before.char_indices().rev().take(LONGEST + 1).find(|(_, letter)| !is_of_word(*letter))?;
    let kind = match mark {
        '@' => Kind::Person,
        '#' => Kind::Issue,
        ':' => Kind::Emoji,
        _ => return None,
    };
    // In "mara@example.org" and "10:30" it is no mark.
    let is_first = before[..at].chars().next_back().is_none_or(|letter| letter.is_whitespace() || "([{\"'".contains(letter));
    let word = &before[at + mark.len_utf8()..];
    if !is_first || kind == Kind::Emoji && word.chars().count() < SHORTEST_EMOJI {
        return None;
    }
    Some(Wish { kind, from: before[..at].encode_utf16().count(), word: word.to_owned() })
}

fn is_of_word(letter: char) -> bool {
    letter.is_alphanumeric() || matches!(letter, '-' | '_' | '.' | '+')
}

/// People to mention, or for a line about co-authors those whose address may be used.
pub(crate) fn of_people(people: Vec<Mention>, for_co_author: bool) -> Vec<Suggestion> {
    let suggestion = |person: Mention| {
        let name = if person.name.trim().is_empty() { person.login.clone() } else { person.name };
        let insert = if for_co_author { format!("{name} <{}>", person.email?) } else { format!("@{}", person.login) };
        Some(Suggestion { insert, name: shown::line(&person.login), detail: shown::line(&name) })
    };
    people.into_iter().filter_map(suggestion).take(MOST).collect()
}

pub(crate) fn of_issues(issues: Vec<Issue>) -> Vec<Suggestion> {
    let suggestion = |issue: Issue| Suggestion {
        insert: format!("#{}", issue.number),
        name: format!("#{}", issue.number),
        detail: shown::line(&issue.title),
    };
    issues.into_iter().map(suggestion).take(MOST).collect()
}

/// The emoji whose names have `word` in them, those that begin with it first. The character itself is written: every service and every terminal shows
/// it, while `:name:` is understood by some only.
pub(crate) fn of_emoji(word: &str) -> Vec<Suggestion> {
    let word = word.to_lowercase();
    let begins = EMOJI.iter().filter(|(name, _)| name.starts_with(&word));
    let has = EMOJI.iter().filter(|(name, _)| !name.starts_with(&word) && name.contains(&word));
    let suggestion = |(name, letter): &(&str, &str)| Suggestion {
        insert: (*letter).to_owned(),
        name: (*letter).to_owned(),
        detail: name.replace('_', " "),
    };
    begins.chain(has).map(suggestion).take(MOST).collect()
}

/// Those that are written in messages of commits, by what they are called in chats and at the services.
const EMOJI: &[(&str, &str)] = &[
    ("adhesive_bandage", "🩹"),
    ("alembic", "⚗️"),
    ("alien", "👽️"),
    ("ambulance", "🚑️"),
    ("anchor", "⚓️"),
    ("apple", "🍎"),
    ("arrow_down", "⬇️"),
    ("arrow_up", "⬆️"),
    ("art", "🎨"),
    ("beers", "🍻"),
    ("bell", "🔔"),
    ("bento", "🍱"),
    ("bookmark", "🔖"),
    ("books", "📚"),
    ("boom", "💥"),
    ("bricks", "🧱"),
    ("broom", "🧹"),
    ("bug", "🐛"),
    ("bulb", "💡"),
    ("busts_in_silhouette", "👥"),
    ("camera_flash", "📸"),
    ("card_file_box", "🗃️"),
    ("chart_with_upwards_trend", "📈"),
    ("children_crossing", "🚸"),
    ("clap", "👏"),
    ("closed_lock_with_key", "🔐"),
    ("clown_face", "🤡"),
    ("coffin", "⚰️"),
    ("construction", "🚧"),
    ("construction_worker", "👷"),
    ("dizzy", "💫"),
    ("egg", "🥚"),
    ("eyes", "👀"),
    ("fire", "🔥"),
    ("gear", "⚙️"),
    ("gift", "🎁"),
    ("globe_with_meridians", "🌐"),
    ("goal_net", "🥅"),
    ("green_heart", "💚"),
    ("hammer", "🔨"),
    ("heart", "❤️"),
    ("heavy_minus_sign", "➖"),
    ("heavy_plus_sign", "➕"),
    ("hourglass", "⌛️"),
    ("iphone", "📱"),
    ("key", "🔑"),
    ("label", "🏷️"),
    ("lipstick", "💄"),
    ("lock", "🔒️"),
    ("loud_sound", "🔊"),
    ("mag", "🔍️"),
    ("memo", "📝"),
    ("money_with_wings", "💸"),
    ("monocle_face", "🧐"),
    ("mute", "🔇"),
    ("necktie", "👔"),
    ("no_entry", "⛔️"),
    ("ok_hand", "👌"),
    ("package", "📦️"),
    ("page_facing_up", "📄"),
    ("partying_face", "🥳"),
    ("passport_control", "🛂"),
    ("pencil2", "✏️"),
    ("penguin", "🐧"),
    ("poop", "💩"),
    ("pushpin", "📌"),
    ("rainbow", "🌈"),
    ("recycle", "♻️"),
    ("rewind", "⏪️"),
    ("robot", "🤖"),
    ("rocket", "🚀"),
    ("rotating_light", "🚨"),
    ("safety_vest", "🦺"),
    ("scissors", "✂️"),
    ("see_no_evil", "🙈"),
    ("seedling", "🌱"),
    ("shield", "🛡️"),
    ("smile", "😄"),
    ("sparkles", "✨"),
    ("speech_balloon", "💬"),
    ("star", "⭐️"),
    ("stethoscope", "🩺"),
    ("tada", "🎉"),
    ("technologist", "🧑‍💻"),
    ("test_tube", "🧪"),
    ("thinking", "🤔"),
    ("thought_balloon", "💭"),
    ("thread", "🧵"),
    ("thumbsdown", "👎"),
    ("thumbsup", "👍"),
    ("triangular_flag_on_post", "🚩"),
    ("truck", "🚚"),
    ("twisted_rightwards_arrows", "🔀"),
    ("umbrella", "☔️"),
    ("warning", "⚠️"),
    ("wastebasket", "🗑️"),
    ("wave", "👋"),
    ("wheelchair", "♿️"),
    ("white_check_mark", "✅"),
    ("wrench", "🔧"),
    ("x", "❌"),
    ("zap", "⚡️"),
];

#[cfg(test)]
mod tests {
    use super::*;

    fn found(text: &str) -> Option<(Kind, usize, String)> {
        wish(text, text.encode_utf16().count()).map(|wish| (wish.kind, wish.from, wish.word))
    }

    #[test]
    fn what_strangers_wrote_shows_what_is_hidden_in_it() {
        let issue = Issue { number: 7, title: "Longer\u{202e}bow".into() };
        assert_eq!(of_issues(vec![issue])[0].detail, "Longer\\u{202e}bow");
    }

    #[test]
    fn a_word_with_a_mark_at_the_cursor_is_looked_for() {
        assert_eq!(found("Thanks @mar"), Some((Kind::Person, 7, "mar".into())));
        assert_eq!(found("@"), Some((Kind::Person, 0, String::new())));
        assert_eq!(found("Mend the mast (#12"), Some((Kind::Issue, 15, "12".into())));
        assert_eq!(found("line\n:spark"), Some((Kind::Emoji, 5, "spark".into())));
        // Qt counts the boat as two.
        assert_eq!(found("⛵🚤 #1"), Some((Kind::Issue, 4, "1".into())));
    }

    #[test]
    fn what_is_no_mark_is_left_alone() {
        for text in ["", "sail", "mara@example", "at 10:30", "Fix:", ":)", ":D", "@mara ", "C#", "std::fs", "a@"] {
            assert_eq!(found(text), None, "{text}");
        }
        assert_eq!(found(&format!("@{}", "a".repeat(LONGEST + 1))), None);
    }

    #[test]
    fn only_what_stands_before_the_cursor_counts() {
        assert_eq!(wish("@mara sails", 3).unwrap().word, "ma");
        assert_eq!(wish("@mara", 0), None);
        assert_eq!(wish("@mara", 99).unwrap().word, "mara");
    }

    #[test]
    fn people_are_mentioned_or_named_with_their_address() {
        let person = |login: &str, name: &str, email: Option<&str>| Mention {
            login: login.into(),
            name: name.into(),
            email: email.map(Into::into),
            avatar: None,
        };
        let people = vec![person("mara", "Mara Lind", Some("mara@example.org")), person("tove", "", None)];
        let all = of_people(people.clone(), false);
        assert_eq!(all.iter().map(|one| one.insert.as_str()).collect::<Vec<_>>(), ["@mara", "@tove"]);
        assert_eq!((all[1].name.as_str(), all[1].detail.as_str()), ("tove", "tove"));
        let authors = of_people(people, true);
        assert_eq!(authors.len(), 1, "without an address nobody is a co-author");
        assert_eq!(authors[0].insert, "Mara Lind <mara@example.org>");
    }

    #[test]
    fn no_more_are_shown_than_can_be_looked_over() {
        let issues = (1..30).map(|number| Issue { number, title: format!("Leak {number}") }).collect();
        let all = of_issues(issues);
        assert_eq!((all.len(), all[0].insert.as_str(), all[0].detail.as_str()), (MOST, "#1", "Leak 1"));
        assert_eq!(of_emoji("e").len(), MOST);
    }

    #[test]
    fn names_that_begin_with_the_word_come_first() {
        let all = of_emoji("Lock");
        assert_eq!(all[0].detail, "lock");
        assert_eq!(all[1].detail, "closed lock with key");
        assert!(of_emoji("zzz").is_empty());
    }

    #[test]
    fn every_emoji_is_there_once_and_can_be_typed() {
        let names: std::collections::HashSet<_> = EMOJI.iter().map(|(name, _)| name).collect();
        assert_eq!(names.len(), EMOJI.len());
        assert!(EMOJI.iter().all(|(name, letter)| name.chars().all(is_of_word) && !letter.is_ascii()));
    }
}
