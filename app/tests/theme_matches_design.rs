//! `Theme.qml` holds the tokens of `docs/DESIGN.md` §2, and its colours can be read on each other.
//!
//! Both files are read as text, so this needs no Qt. The accent's colours come from the core at run time; their values for Blue
//! stand in the tests' `Session`.

// The functions that read the files stop the test they are called from; Clippy sees tests only in what is marked as one.
#![allow(clippy::panic)]

use std::collections::BTreeMap;
use std::path::Path;

fn read(path: &str) -> String {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join(path);
    std::fs::read_to_string(&path).unwrap_or_else(|error| panic!("{}: {error}", path.display()))
}

fn design() -> String {
    read("../docs/DESIGN.md")
}

/// The text of one `### 2.x` part of DESIGN.
fn part<'a>(design: &'a str, heading: &str) -> &'a str {
    let start = design.find(heading).unwrap_or_else(|| panic!("DESIGN has no \"{heading}\""));
    let rest = &design[start + heading.len()..];
    let end = rest.find("\n### ").into_iter().chain(rest.find("\n## ")).min().unwrap_or(rest.len());
    &rest[..end]
}

/// The rows of the tables in a part, without heading and rule.
fn rows(part: &str) -> Vec<Vec<&str>> {
    part.lines()
        .filter(|line| line.starts_with("| `"))
        .map(|line| line.trim().trim_matches('|').split('|').map(str::trim).collect())
        .collect()
}

/// What stands between backticks.
fn quoted(text: &str) -> Vec<&str> {
    text.split('`').skip(1).step_by(2).collect()
}

/// The numbers in a cell: "1280 × 800", "30, 34".
fn numbers(text: &str) -> Vec<u32> {
    text.split(|c: char| !c.is_ascii_digit()).filter_map(|word| word.parse().ok()).collect()
}

/// `name` and what is behind its colon, for each property of a QML file.
fn properties(qml: &str) -> BTreeMap<&str, &str> {
    qml.lines()
        .filter_map(|line| {
            let line = line.trim().trim_start_matches("readonly ").strip_prefix("property ")?;
            let (declared, value) = line.split_once(':')?;
            Some((declared.split_whitespace().nth(1)?, value.trim()))
        })
        .collect()
}

fn value<'a>(properties: &BTreeMap<&str, &'a str>, token: &str) -> &'a str {
    properties.get(token).unwrap_or_else(|| panic!("no token `{token}`"))
}

/// The pixels of a size: `12`, `scaled(12)`, `scaledLine(18)`, `scaledTarget(28)`, `reduceMotion ? 0 : 100`.
fn pixels(value: &str) -> u32 {
    let inner = value.rsplit(['(', ':']).next().unwrap_or(value).trim().trim_end_matches(')');
    inner.parse().unwrap_or_else(|_| panic!("no size: {value}"))
}

/// The two colours at the end of `… (dark ? "#323232" : "#ececec")`.
fn dark_and_light(value: &str) -> (String, String) {
    let start = value.rfind("dark ? \"").unwrap_or_else(|| panic!("no colours for dark and light: {value}"));
    let found: Vec<_> = value[start..].split('"').skip(1).step_by(2).collect();
    assert_eq!(found.len(), 2, "{value}");
    (found[0].to_owned(), found[1].to_owned())
}

/// Every colour of §2.1 as the interface has it, without the scrim.
fn colours() -> BTreeMap<String, (String, String)> {
    let theme = read("qml/Theme.qml");
    let session = read("qml/tests/mock/Session.qml");
    let (theme, session) = (properties(&theme), properties(&session));
    rows(part(&design(), "### 2.1 Colours"))
        .into_iter()
        .map(|row| quoted(row[0])[0].to_owned())
        .filter(|token| token != "scrim")
        .map(|token| {
            let own = value(&theme, &token);
            let from_session = own.ends_with(&format!("Session.{token}"));
            let pair = dark_and_light(if from_session { value(&session, &token) } else { own });
            (token, pair)
        })
        .collect()
}

#[test]
fn colours_are_those_of_the_design() {
    let ours = colours();
    let design = design();
    let rows = rows(part(&design, "### 2.1 Colours"));
    assert!(rows.len() > 30, "the table was not read: {} rows", rows.len());
    for row in rows {
        let token = quoted(row[0])[0];
        let (dark, light) = (quoted(row[1])[0], quoted(row[2])[0]);
        if token == "scrim" {
            assert_eq!((dark, light), ("rgba(0,0,0,0.50)", "rgba(36,36,36,0.30)"));
            let theme = read("qml/Theme.qml");
            let scrim = value(&properties(&theme), "scrim").to_owned();
            assert!(scrim.contains("dark ? Qt.rgba(0, 0, 0, 0.50) : Qt.rgba(36 / 255, 36 / 255, 36 / 255, 0.30)"), "{scrim}");
            continue;
        }
        assert_eq!(ours[token], (dark.to_owned(), light.to_owned()), "`{token}`");
    }
}

#[test]
fn hover_and_press_are_those_of_the_design() {
    let design = design();
    let words = part(&design, "### 2.1 Colours").split_whitespace().collect::<Vec<_>>().join(" ");
    assert!(words.contains("Hover is `text` at 7 % (dark) or 6 % (light) over what is underneath, press 11 % or 10 %."), "{words}");
    let theme = read("qml/Theme.qml");
    let theme = properties(&theme);
    assert!(value(&theme, "hoverOpacity").ends_with("dark ? 0.07 : 0.06"));
    assert!(value(&theme, "pressOpacity").ends_with("dark ? 0.11 : 0.10"));
}

#[test]
fn type_is_that_of_the_design() {
    let theme = read("qml/Theme.qml");
    let theme = properties(&theme);
    let design = design();
    let rows = rows(part(&design, "### 2.2 Type"));
    assert_eq!(rows.len(), 10);
    for row in rows {
        let token = quoted(row[0])[0];
        let sizes = numbers(row[1]);
        let (size, line) = (value(&theme, token), value(&theme, &format!("{token}Line")).to_owned());
        assert!(size.starts_with("scaled(") && line.starts_with("scaledLine("), "`{token}` follows the text size");
        assert_eq!(vec![pixels(size), pixels(&line)], sizes, "`{token}`");
    }
}

#[test]
fn spaces_and_corners_are_those_of_the_design() {
    let theme = read("qml/Theme.qml");
    let theme = properties(&theme);
    let design = design();
    let words = part(&design, "### 2.3 Space, corners, sizes");
    let (spaces, corners) = words.split_once("Corners:").expect("spaces, then corners");
    let mut listed = numbers(spaces.split_once("Space:").expect("the spaces").1);
    let mut ours: Vec<u32> = theme.iter().filter(|(name, _)| name.starts_with("space")).map(|(_, value)| pixels(value)).collect();
    listed.sort_unstable();
    ours.sort_unstable();
    assert_eq!(ours, listed);
    for space in listed {
        assert_eq!(pixels(value(&theme, &format!("space{space}"))), space);
    }

    let corners = corners.split_once("\n\n").expect("a table after the corners").0;
    let mut pieces = corners.split('`').skip(1);
    let mut seen = 0;
    while let (Some(token), Some(after)) = (pieces.next(), pieces.next()) {
        assert_eq!(pixels(value(&theme, token)), numbers(after)[0], "`{token}`");
        seen += 1;
    }
    assert_eq!(seen, 6);
}

#[test]
fn sizes_are_those_of_the_design() {
    let theme = read("qml/Theme.qml");
    let theme = properties(&theme);
    let design = design();
    let rows = rows(part(&design, "### 2.3 Space, corners, sizes"));
    assert!(rows.len() > 15, "the table was not read: {} rows", rows.len());
    let mut further = 0;
    for row in rows {
        let tokens = quoted(row[0]);
        let sizes = numbers(row[1]);
        assert_eq!(tokens.len(), sizes.len(), "{row:?}");
        for (token, size) in tokens.iter().zip(sizes) {
            assert_eq!(pixels(value(&theme, token)), size, "`{token}`");
        }
        // Sizes that have no token of their own in the table stand in the words beside it.
        let named: &[&str] = match tokens[0] {
            "windowWidth" => &["windowMinWidth", "windowMinHeight"],
            "sidebarWidth" => &["sidebarMin", "sidebarMax"],
            "tabHeight" => &["tabUnderline"],
            "rowDiff" => &["diffNumberColumn", "diffChoiceColumn", "diffSignColumn"],
            "iconButton" => &["iconButtonTarget"],
            "focusRing" => {
                assert!(value(&theme, "focusRingGap").ends_with(&format!(": {}", numbers(row[2])[0])));
                &[]
            }
            _ => &[],
        };
        let ours: Vec<u32> = named.iter().map(|token| pixels(value(&theme, token))).collect();
        if !named.is_empty() {
            assert_eq!(ours, numbers(row[2]), "{named:?}");
            further += named.len();
        }
    }
    assert_eq!(further, 9);
}

#[test]
fn motion_and_shadows_are_those_of_the_design() {
    let theme = read("qml/Theme.qml");
    let theme = properties(&theme);
    let design = design();
    let words = part(&design, "### 2.4 Motion and height");
    for token in ["durationFast", "durationNormal", "durationSlow"] {
        let after = words.split_once(&format!("`{token}`")).expect(token).1;
        let ours = value(&theme, token);
        assert!(ours.starts_with("reduceMotion ? 0 :"), "`{token}` obeys reduced motion");
        assert_eq!(pixels(ours), numbers(after)[0], "`{token}`");
    }
    assert!(words.contains("in `OutCubic`, out `InCubic`"));
    assert_eq!((value(&theme, "easingIn"), value(&theme, "easingOut")), ("Easing.OutCubic", "Easing.InCubic"));
    assert!(words.contains("menus and tooltips 0 8 24, foldouts and dialogs 0 16 48"));
    let shadows = ["shadowPopupOffset", "shadowPopupBlur", "shadowDialogOffset", "shadowDialogBlur"];
    assert_eq!(shadows.map(|token| value(&theme, token)), ["8", "24", "16", "48"]);
}

/// Red, green and blue from 0 to 1.
type Rgb = [f64; 3];

fn rgb(colour: &str) -> Rgb {
    let digits = colour.strip_prefix('#').filter(|digits| digits.len() == 6).unwrap_or_else(|| panic!("no colour: {colour}"));
    [0, 2, 4].map(|at| f64::from(u8::from_str_radix(&digits[at..at + 2], 16).unwrap_or_else(|_| panic!("no colour: {colour}"))) / 255.0)
}

fn over(top: Rgb, opacity: f64, ground: Rgb) -> Rgb {
    [0, 1, 2].map(|at| top[at].mul_add(opacity, ground[at] * (1.0 - opacity)))
}

/// The contrast of WCAG 2, from 1 to 21.
fn contrast(one: Rgb, other: Rgb) -> f64 {
    let luminance = |colour: Rgb| {
        let [red, green, blue] = colour.map(|part| if part <= 0.04045 { part / 12.92 } else { ((part + 0.055) / 1.055).powf(2.4) });
        0.2126 * red + 0.7152 * green + 0.0722 * blue
    };
    let (one, other) = (luminance(one), luminance(other));
    (one.max(other) + 0.05) / (one.min(other) + 0.05)
}

/// Which token stands on which, as the controls use them.
const READ: &[(&[&str], &[&str])] = &[
    (&["text", "textSoft", "muted", "accent", "accentHover", "positive", "warning", "negative"], &["window", "pane", "raised"]),
    (&["text"], &["selection", "selectionInactive"]),
    (&["textSoft"], &["avatar"]),
    (&["text"], &["titleButton"]),
    (&["accentOn"], &["accentFill", "accentFillHover", "accentFillPress", "danger"]),
    (
        &["text", "codeKeyword", "codeString", "codeNumber", "codeType", "codeComment"],
        &["pane", "diffAdd", "diffDelete", "diffAddGutter", "diffDeleteGutter"],
    ),
    (&["textSoft"], &["diffAddGutter", "diffDeleteGutter"]),
];
const MARKS: &[(&[&str], &[&str])] = &[(&["accentOn"], &["controlOn"]), (&["controlOn", "accent"], &["window", "pane", "raised"])];

#[test]
fn what_is_read_stands_out_from_its_ground() {
    let colours = colours();
    let mut faults = Vec::new();
    for (pairs, least) in [(READ, 4.5), (MARKS, 3.0)] {
        for (tops, grounds) in pairs {
            for (top, ground) in tops.iter().flat_map(|top| grounds.iter().map(move |ground| (*top, *ground))) {
                let (top_pair, ground_pair) = (&colours[top], &colours[ground]);
                for (mode, one, other) in [("dark", &top_pair.0, &ground_pair.0), ("light", &top_pair.1, &ground_pair.1)] {
                    let found = contrast(rgb(one), rgb(other));
                    if found < least {
                        faults.push(format!("{mode}: `{top}` on `{ground}` is {found:.2}, not {least}"));
                    }
                }
            }
        }
    }
    assert!(faults.is_empty(), "{}", faults.join("\n"));
}

#[test]
fn words_stay_readable_under_the_pointer() {
    let colours = colours();
    for ground in ["window", "pane", "raised"] {
        for top in ["text", "textSoft"] {
            let modes = [
                (&colours["text"].0, &colours[top].0, &colours[ground].0, [0.07, 0.11]),
                (&colours["text"].1, &colours[top].1, &colours[ground].1, [0.06, 0.10]),
            ];
            for (veil, top_colour, ground_colour, opacities) in modes {
                for opacity in opacities {
                    let found = contrast(rgb(top_colour), over(rgb(veil), opacity, rgb(ground_colour)));
                    assert!(found >= 4.5, "`{top}` on `{ground}` under {opacity} of `text` is {found:.2}");
                }
            }
        }
    }
}

/// A menu entry that deletes is `negative` at rest and `text` under the pointer, where `negative` would be too close to the ground.
#[test]
fn entries_that_delete_are_readable_at_rest_and_under_the_pointer() {
    let entry = read("qml/Controls/MenuItem.qml");
    let ink = value(&properties(&entry), "ink").to_owned();
    assert_eq!(ink, "!enabled ? Theme.faint : danger && !highlighted && !down ? Theme.negative : Theme.text");
    let colours = colours();
    let (text, negative, raised) = (&colours["text"], &colours["negative"], &colours["raised"]);
    let modes = [(&text.0, &negative.0, &raised.0, [0.07, 0.11]), (&text.1, &negative.1, &raised.1, [0.06, 0.10])];
    for (text, negative, raised, opacities) in modes {
        assert!(contrast(rgb(negative), rgb(raised)) >= 4.5, "{negative} on {raised}");
        for opacity in opacities {
            let found = contrast(rgb(text), over(rgb(text), opacity, rgb(raised)));
            assert!(found >= 4.5, "{text} on {raised} under {opacity} is {found:.2}");
        }
    }
}

#[test]
fn higher_contrast_draws_every_edge_at_three_to_one() {
    let theme = read("qml/Theme.qml");
    let (dark, light) = dark_and_light(value(&properties(&theme), "borderHighContrast"));
    let design = design();
    let words = part(&design, "### 2.1 Colours").split_whitespace().collect::<Vec<_>>().join(" ");
    let becomes = words.split_once("Higher contrast: `borderStrong` becomes ").expect("the edges in higher contrast").1;
    assert_eq!(quoted(becomes)[..2], [dark.as_str(), light.as_str()]);
    let colours = colours();
    for ground in ["window", "pane", "raised"] {
        for (edge, ground_colour) in [(&dark, &colours[ground].0), (&light, &colours[ground].1)] {
            let found = contrast(rgb(edge), rgb(ground_colour));
            assert!(found >= 3.0, "{edge} on `{ground}` is {found:.2}");
        }
    }
}

#[test]
fn contrast_is_worked_out_as_wcag_says() {
    assert!((contrast(rgb("#ffffff"), rgb("#000000")) - 21.0).abs() < 1e-9);
    assert!((contrast(rgb("#777777"), rgb("#ffffff")) - 4.478).abs() < 0.001);
    assert!((contrast(rgb("#123456"), rgb("#123456")) - 1.0).abs() < 1e-9);
}
