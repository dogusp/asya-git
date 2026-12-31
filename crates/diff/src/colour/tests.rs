use proptest::prelude::*;

use super::*;

fn language(name: &str) -> &'static Language {
    Language::of(&RepoPath::new(name).unwrap()).unwrap()
}

/// The coloured parts of some lines, each with the first letter of its class.
fn parts(file: &str, lines: &[&str]) -> Vec<String> {
    let mut state = LexState::default();
    let mut parts = Vec::new();
    for line in lines {
        let (coloured, after) = language(file).colour(line, state);
        parts.extend(coloured.iter().map(|part| {
            let class = match part.class {
                Class::Keyword => 'k',
                Class::String => 's',
                Class::Number => 'n',
                Class::Type => 't',
                Class::Comment => 'c',
            };
            format!("{class}:{}", &line[part.range.clone()])
        }));
        state = after;
    }
    parts
}

#[test]
fn languages_are_found_by_name() {
    for (file, name) in
        [("src/a.rs", "Rust"), ("A.HPP", "C and C++"), ("x/Dockerfile", "Dockerfile"), ("CMakeLists.txt", "CMake"), ("Cargo.lock", "TOML")]
    {
        assert_eq!(language(file).name, name, "{file}");
    }
    for file in ["README", "a.txt", ".rs", "rs"] {
        assert!(Language::of(&RepoPath::new(file).unwrap()).is_none(), "{file}");
    }
}

#[test]
fn a_file_name_means_one_language() {
    let mut seen = std::collections::HashSet::new();
    for language in languages::ALL {
        for name in language.extensions.iter().chain(language.files) {
            assert!(seen.insert(name), "{name} is in two languages");
        }
        for extension in language.extensions {
            assert_eq!(*extension, extension.to_lowercase());
        }
        if language.grammar.ignore_case {
            for word in language.grammar.keywords.iter().chain(language.grammar.types) {
                assert_eq!(*word, word.to_lowercase(), "{}", language.name);
            }
        }
    }
}

#[test]
fn rust() {
    assert_eq!(
        parts("a.rs", &["pub fn f<'a>(x: &'a str) -> Option<u8> { 'x' + '\\'' + 0xff_u8 + 1.5e-3 } // end"]),
        ["k:pub", "k:fn", "t:str", "t:Option", "t:u8", "s:'x'", "s:'\\''", "n:0xff_u8", "n:1.5e-3", "c:// end"]
    );
    assert_eq!(
        parts("a.rs", &["/* a /* b */", "still */ let r#type = 1..20;"]),
        ["c:/* a /* b */", "c:still */", "k:let", "k:type", "n:1", "n:20"]
    );
    assert_eq!(parts("a.rs", &["r#\"a \" b", "c\"# if \"x\\\"", "y\" MAX"]), ["s:r#\"a \" b", "s:c\"#", "k:if", "s:\"x\\\"", "s:y\""]);
}

#[test]
fn c_and_its_family() {
    assert_eq!(
        parts("a.c", &["  #  include \"x.h\"", "int a = '\\n'; /* b", "*/ return;"]),
        ["k:#  include", "s:\"x.h\"", "t:int", "s:'\\n'", "c:/* b", "c:*/", "k:return"]
    );
    // A text nobody closed ends with its line.
    assert_eq!(parts("a.java", &["\"open", "class A"]), ["s:\"open", "k:class", "t:A"]);
    assert_eq!(parts("a.ts", &["const s = `a", "${b}` + $if"]), ["k:const", "s:`a", "s:${b}`"]);
}

#[test]
fn scripts() {
    assert_eq!(
        parts("a.py", &["def f(): # x", "  \"\"\"doc", "if\"\"\"", "return None"]),
        ["k:def", "c:# x", "s:\"\"\"doc", "s:if\"\"\"", "k:return", "k:None"]
    );
    assert_eq!(parts("a.sh", &["if [ $# = 1 ]; then # ok", "echo 'a\\' b"]), ["k:if", "n:1", "k:then", "c:# ok", "s:'a\\'"]);
    assert_eq!(parts("a.lua", &["--[[ a", "b ]] local x -- c"]), ["c:--[[ a", "c:b ]]", "k:local", "c:-- c"]);
    assert_eq!(
        parts("a.sql", &["SELECT Count(*) FROM t -- all", "WHERE a = 'it''s'"]),
        ["k:SELECT", "k:FROM", "c:-- all", "k:WHERE", "s:'it''s'"]
    );
}

#[test]
fn data() {
    assert_eq!(parts("a.json", &["{\"a\": [1, -2.5, true]}"]), ["s:\"a\"", "n:1", "n:2.5", "k:true"]);
    assert_eq!(parts("a.yaml", &["- name: don't do # that", "  url: http://x#y"]), ["k:name", "c:# that", "k:url"]);
    assert_eq!(parts("a.toml", &["key = \"v\" # c", "[a.b]"]), ["k:key", "s:\"v\"", "c:# c"]);
}

#[test]
fn markup() {
    assert_eq!(
        parts("a.html", &["<!-- a", "b --> it's <a href=\"x", "y\" id=z>5 < 6</a>"]),
        ["c:<!-- a", "c:b -->", "k:a", "t:href", "s:\"x", "s:y\"", "t:id", "t:z", "k:a"]
    );
}

#[test]
fn each_file_has_its_own_state() {
    let mut painter = Painter::new(language("a.c"));
    assert_eq!(painter.line(LineKind::Deleted, "/*").len(), 1);
    assert_eq!(painter.line(LineKind::Added, "if").first().unwrap().class, Class::Keyword);
    // In the old file this line is still a comment; what is shown is the new one.
    assert_eq!(painter.line(LineKind::Context, "for */").first().unwrap().class, Class::Keyword);
    assert_eq!(painter.line(LineKind::Deleted, "if").first().unwrap().class, Class::Keyword);
}

#[test]
fn a_long_hostile_line_takes_no_time() {
    let started = std::time::Instant::now();
    for (file, piece) in
        [("a.rs", "/*"), ("a.rs", "r#\""), ("a.rs", "'"), ("a.yaml", "- a:"), ("a.html", "<"), ("a.c", " #"), ("a.lua", "--[")]
    {
        let _ = language(file).colour(&piece.repeat(200_000), LexState::default());
        let _ = language(file).colour(&format!("{}{}", " ".repeat(200_000), piece.repeat(100_000)), LexState::default());
    }
    // Reading such a line once is a matter of milliseconds, reading it once for each of its characters one of hours.
    assert!(started.elapsed() < std::time::Duration::from_secs(60));
}

proptest! {
    #[test]
    fn any_text_in_any_language(
        index in 0..languages::ALL.len(),
        lines in proptest::collection::vec(proptest::collection::vec(proptest::sample::select(vec![
            "\"", "'", "`", "\"\"\"", "'''", "\\", "/*", "*/", "//", "#", "--", "--[[", "]]", "<!--", "-->", "<", ">", "</", "r#\"", "\"#", "R\"(", ")\"", "@\"",
            " ", "a", "if", "ü", "語", "\u{1f600}", "1", ".", "e", "+", "-", ":", "=", "$", "<#", "#>", "\t",
        ]), 0..12), 0..5),
    ) {
        let mut state = LexState::default();
        for line in &lines {
            let line = line.concat();
            let (coloured, after) = languages::ALL[index].colour(&line, state);
            let mut end = 0;
            for part in coloured {
                prop_assert!(part.range.start >= end && part.range.start < part.range.end);
                prop_assert!(line.get(part.range.clone()).is_some());
                end = part.range.end;
            }
            state = after;
        }
    }
}
