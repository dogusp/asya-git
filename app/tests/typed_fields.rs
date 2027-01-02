//! No field of the app asks for a token, an app password or an access token (docs/DESIGN.md §5): signing in is the browser's alone. This reads the
//! QML of every dialog and page as text, and needs neither Qt nor a screen. The labels that Rust gives are looked at in `app/src/asked.rs`.

// A test that can't go on fails, in its helpers too; Clippy sees tests only in what is marked as one.
#![allow(clippy::expect_used, clippy::unwrap_used, clippy::panic)]

use std::{fs, path::Path};

include!("../qml_module.rs");

/// What no field may have in its words.
const NEVER_TYPED: [&str; 6] = ["token", "password", "passcode", "api key", "access key", "credential"];

/// What asks for one, wherever it stands.
const NEVER_ASKED: [&str; 8] =
    ["app password", "access token", "api token", "api key", "your token", "a token here", "enter a token", "paste a token"];

/// Where something hidden is typed: for SSH, and the application's secret of an own Bitbucket Data Center.
const WITH_SECRETS: [&str; 2] = ["qml/Start/SignInSteps.qml", "qml/Window/AskedSecretDialog.qml"];

fn source(file: &str) -> String {
    let text = fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(file)).unwrap_or_else(|error| panic!("{file}: {error}"));
    without_comments(&text)
}

/// Without the lines that are only a comment.
fn without_comments(text: &str) -> String {
    text.lines().filter(|line| !line.trim_start().starts_with("//")).collect::<Vec<_>>().join("\n")
}

/// Whether something can be typed into an element of this type.
fn is_field(element: &str) -> bool {
    let name = element.rsplit('.').next().unwrap_or(element);
    name.starts_with(char::is_uppercase) && (name.ends_with("Field") || ["TextArea", "TextInput", "TextEdit"].contains(&name))
}

/// The inside of every field, from its brace to the one that closes it. Braces in texts and comments don't count.
fn fields(source: &str) -> Vec<&str> {
    let is_of_a_name = |letter: char| letter.is_alphanumeric() || letter == '_' || letter == '.';
    let mut found = Vec::new();
    for (at, _) in source.match_indices('{') {
        let before = source[..at].trim_end();
        let start =
            before.char_indices().rev().find(|(_, letter)| !is_of_a_name(*letter)).map_or(0, |(last, letter)| last + letter.len_utf8());
        if is_field(&before[start..]) {
            found.push(inside(&source[at..]));
        }
    }
    found
}

fn inside(from: &str) -> &str {
    let (mut depth, mut quote, mut is_escaped) = (0, None, false);
    let mut is_comment = false;
    for (at, letter) in from.char_indices() {
        if is_comment {
            is_comment = letter != '\n';
            continue;
        }
        match (quote, letter) {
            _ if is_escaped => is_escaped = false,
            (Some(_), '\\') => is_escaped = true,
            (Some(open), _) if letter == open => quote = None,
            (None, '"' | '\'' | '`') => quote = Some(letter),
            (None, '/') if from[at..].starts_with("//") => is_comment = true,
            (None, '{') => depth += 1,
            (None, '}') => {
                depth -= 1;
                if depth == 0 {
                    return &from[..=at];
                }
            }
            _ => {}
        }
    }
    panic!("a brace is not closed: {from}");
}

/// The texts in double quotes, in small letters.
fn texts(source: &str) -> Vec<String> {
    source.lines().flat_map(|line| line.split('"').skip(1).step_by(2)).map(str::to_lowercase).collect()
}

/// What a field asks for that it may not. Its note can say what does *not* belong there.
fn asked_for(field: &str) -> Vec<String> {
    let asks = |line: &&str| !line.trim_start().starts_with("note:") || !line.contains("Not a ");
    let words = texts(&field.lines().filter(asks).collect::<Vec<_>>().join("\n"));
    words.into_iter().filter(|text| NEVER_TYPED.iter().any(|never| text.contains(never))).collect()
}

#[test]
fn no_field_asks_for_a_token() {
    let mut count = 0;
    for (file, _) in QML_FILES {
        let source = source(file);
        for field in fields(&source) {
            count += 1;
            assert_eq!(asked_for(field), Vec::<String>::new(), "{file}: {field}");
        }
        for text in texts(&source) {
            assert!(!NEVER_ASKED.iter().any(|never| text.contains(never)), "{file}: {text}");
        }
    }
    assert!(count > 20, "only {count} fields were found: this looks for them in the wrong way");
}

#[test]
fn something_hidden_is_typed_in_two_places_only() {
    let with_secrets: Vec<_> = QML_FILES
        .iter()
        .map(|(file, _)| *file)
        .filter(|file| fields(&source(file)).iter().any(|field| field.contains("secret: true")))
        .collect();
    assert_eq!(with_secrets, WITH_SECRETS);
    // Nobody hides what is typed in a way of their own.
    let hiding: Vec<_> = QML_FILES.iter().map(|(file, _)| *file).filter(|file| source(file).contains("echoMode")).collect();
    assert_eq!(hiding, ["qml/Controls/TextField.qml"]);
}

#[test]
fn a_field_for_a_token_would_be_found() {
    let found = |source: &str| fields(&without_comments(source)).into_iter().flat_map(asked_for).collect::<Vec<_>>();
    assert_eq!(found("TextField {\n    label: \"Access Token\"\n}"), ["access token"]);
    assert_eq!(found("Column { T.TextField { placeholderText: big ? \"a } b\" : \"App password\" } }"), ["app password"]);
    assert_eq!(found("StoredField { id: x; Button {} placeholder: \"Your token\" }"), ["your token"]);
    assert_eq!(found("TextArea {\n    note: \"Paste your token\"\n}"), ["paste your token"]);
    assert_eq!(found("TextField {\n    note: \"Not a password or token of yours.\"\n}"), Vec::<String>::new());
    assert_eq!(found("TextField {\n    width: 2 // it doesn't {\n    label: \"Token\"\n}"), ["token"]);
    assert_eq!(found("// TextField { label: \"Token\" }\nLabel { text: \"Never type a token\" }"), Vec::<String>::new());
}
