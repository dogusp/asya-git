//! The accent: what is drawn with the colour that was chosen, so that text on it and in it is always read (docs/DESIGN.md §2.1). The rule is
//! Asya Mail's, and DESIGN's values are what it makes of Blue.

use asya_for_git_store::Accent;
use asya_for_git_system::appearance::Rgb;

use super::colour::{BLACK, WHITE, contrast, contrast_through, deepened, mix, mixed_until, rgb};

/// The colours that follow the accent, by their names in `Theme.qml`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Tokens {
    pub(crate) accent: Rgb,
    pub(crate) accent_hover: Rgb,
    pub(crate) accent_fill: Rgb,
    pub(crate) accent_fill_hover: Rgb,
    pub(crate) accent_fill_press: Rgb,
    pub(crate) accent_on: Rgb,
    pub(crate) control_on: Rgb,
    pub(crate) selection: Rgb,
}

/// The colour itself, before anything is made readable. The eight are those of macOS, each a little different on dark and light.
pub(super) fn base(accent: Accent, of_the_system: Option<Rgb>, dark: bool) -> Rgb {
    let (on_dark, on_light) = match accent {
        Accent::System => return of_the_system.unwrap_or_else(|| base(Accent::Blue, None, dark)),
        Accent::Blue => (0x00_91ff, 0x00_88ff),
        Accent::Purple => (0xdb_34f2, 0xcb_30e0),
        Accent::Pink => (0xff_375f, 0xff_2d55),
        Accent::Red => (0xff_4245, 0xff_383c),
        Accent::Orange => (0xff_9230, 0xff_8d28),
        Accent::Yellow => (0xff_d600, 0xff_cc00),
        Accent::Green => (0x30_d158, 0x34_c759),
        Accent::Graphite => (0x8e_8e93, 0x8e_8e93),
    };
    rgb(if dark { on_dark } else { on_light })
}

/// The grounds that an accent stands on, as in `Theme.qml`.
struct Ground {
    window: Rgb,
    pane: Rgb,
    raised: Rgb,
    avatar: Rgb,
    text: Rgb,
    /// The contrast of white on a fill: that of the selection of macOS.
    fill: f64,
}

const DARK: Ground = Ground {
    window: rgb(0x32_3232),
    pane: rgb(0x1e_1e1e),
    raised: rgb(0x38_3838),
    avatar: rgb(0x3c_3c3c),
    text: rgb(0xe0_e0e0),
    fill: 6.27,
};
const LIGHT: Ground = Ground {
    window: rgb(0xec_ecec),
    pane: rgb(0xff_ffff),
    raised: rgb(0xfa_fafa),
    avatar: rgb(0xe0_e0e0),
    text: rgb(0x24_2424),
    fill: 5.37,
};

impl Ground {
    /// Whether `accent` is read everywhere it stands, under the pointer as well.
    fn reads(&self, accent: Rgb) -> bool {
        // The dark theme's; the light one's is a little weaker.
        const HOVER: f64 = 18.0 / 255.0;
        [self.window, self.pane]
            .into_iter()
            .all(|ground| contrast(accent, ground) >= 4.8 && contrast_through(accent, ground, self.text, HOVER) >= 4.5)
            && [self.raised, self.avatar].into_iter().all(|ground| contrast(accent, ground) >= 4.5)
    }
}

impl Tokens {
    /// What `base` becomes on dark or light.
    pub(super) fn of(base: Rgb, dark: bool) -> Self {
        let ground = if dark { &DARK } else { &LIGHT };
        // White on dark and black on light are always read.
        let away = if dark { WHITE } else { BLACK };
        let accent = mixed_until(base, away, |colour| ground.reads(colour));
        let accent_fill = deepened(base, |colour| contrast(WHITE, colour) >= ground.fill);
        let selection = mix(ground.pane, accent, if dark { 0.30 } else { 0.18 });
        Self {
            accent,
            accent_hover: mix(accent, away, if dark { 0.25 } else { 0.22 }),
            accent_fill,
            accent_fill_hover: mix(accent_fill, WHITE, 0.07),
            accent_fill_press: mix(accent_fill, BLACK, 0.11),
            accent_on: WHITE,
            control_on: if dark {
                // The colour of a desktop can be darker than the window it stands on.
                let seen = mixed_until(base, WHITE, |colour| contrast(colour, ground.window) >= 3.5);
                deepened(seen, |colour| contrast(WHITE, colour) >= 3.0)
            } else {
                accent_fill
            },
            selection: if dark { deepened(selection, |colour| contrast(ground.text, colour) >= 7.0) } else { selection },
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    const EIGHT: [Accent; 8] =
        [Accent::Blue, Accent::Purple, Accent::Pink, Accent::Red, Accent::Orange, Accent::Yellow, Accent::Green, Accent::Graphite];

    /// `#rrggbb`, as DESIGN writes it.
    fn written(colour: Rgb) -> String {
        format!("#{:02x}{:02x}{:02x}", colour.red, colour.green, colour.blue)
    }

    #[test]
    fn blue_is_what_the_design_has() {
        let design = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/../docs/DESIGN.md")).unwrap();
        for (column, dark) in [(2, true), (3, false)] {
            let tokens = Tokens::of(base(Accent::Blue, None, dark), dark);
            for (name, colour) in [
                ("accent", tokens.accent),
                ("accentHover", tokens.accent_hover),
                ("accentFill", tokens.accent_fill),
                ("accentFillHover", tokens.accent_fill_hover),
                ("accentFillPress", tokens.accent_fill_press),
                ("accentOn", tokens.accent_on),
                ("controlOn", tokens.control_on),
                ("selection", tokens.selection),
            ] {
                let row = design.lines().find(|line| line.starts_with(&format!("| `{name}` |"))).unwrap();
                let wanted = row.split('|').nth(column).unwrap().trim().trim_matches('`');
                assert_eq!(written(colour), wanted, "{name}, dark: {dark}");
            }
        }
    }

    #[test]
    fn the_systems_colour_is_taken_and_blue_without_one() {
        assert_eq!(base(Accent::System, Some(rgb(0x12_3456)), true), rgb(0x12_3456));
        assert_eq!(base(Accent::System, None, false), base(Accent::Blue, None, false));
        assert_eq!(base(Accent::Red, Some(rgb(0x12_3456)), true), rgb(0xff_4245));
    }

    fn check(base: Rgb, dark: bool) {
        let ground = if dark { &DARK } else { &LIGHT };
        let tokens = Tokens::of(base, dark);
        for under in [ground.window, ground.pane, ground.raised, ground.avatar] {
            assert!(contrast(tokens.accent, under) >= 4.5, "{base:?} on {under:?}");
            assert!(contrast(tokens.accent_hover, under) >= 4.5, "{base:?} under the pointer on {under:?}");
        }
        for fill in [tokens.accent_fill, tokens.accent_fill_hover, tokens.accent_fill_press] {
            assert!(contrast(tokens.accent_on, fill) >= 4.5, "words on {fill:?}");
        }
        assert!(contrast(tokens.accent_on, tokens.control_on) >= 3.0, "the mark of a check box in {base:?}");
        assert!(contrast(ground.text, tokens.selection) >= 4.5, "text on the selection of {base:?}");
    }

    #[test]
    fn all_eight_are_read() {
        for accent in EIGHT {
            for dark in [true, false] {
                check(base(accent, None, dark), dark);
            }
        }
    }

    proptest! {
        #[test]
        fn any_colour_of_a_desktop_is_read(red: u8, green: u8, blue: u8, dark: bool) {
            check(Rgb { red, green, blue }, dark);
        }
    }
}
