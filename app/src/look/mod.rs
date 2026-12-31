//! How the app looks now: what the desktop is set to and what the user chose, put together. `Session` shows it to QML.

mod accent;
mod colour;

use asya_for_git_store::{Motion, Settings, TextSize, Theme};
use asya_for_git_system::appearance::{Appearance, ContrastTheme, Scheme};

pub(crate) use self::accent::Tokens;
use self::colour::{BLACK, WHITE, contrast};
use crate::{
    commands::{CommandId, State},
    desk,
};

/// How much larger or smaller one step makes the text, in per cent.
const STEP: u16 = 10;

/// What `Theme.qml` draws by.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Look {
    pub(crate) dark: bool,
    pub(crate) high_contrast: bool,
    pub(crate) reduce_motion: bool,
    pub(crate) text_scale: f64,
    pub(crate) accent: Tokens,
    /// A contrast theme of Windows, whose colours take the place of ours.
    pub(crate) contrast_theme: Option<ContrastTheme>,
}

impl Look {
    pub(crate) fn of(system: Appearance, settings: &Settings) -> Self {
        let dark = match (system.theme, settings.appearance.theme) {
            // Its own ground says it: whoever chose it did so for every program.
            (Some(theme), _) => contrast(theme.window, WHITE) > contrast(theme.window, BLACK),
            (None, Theme::Dark) => true,
            (None, Theme::Light) => false,
            (None, Theme::System) => system.scheme == Scheme::Dark,
        };
        Self {
            dark,
            high_contrast: system.has_more_contrast,
            reduce_motion: match settings.accessibility.motion {
                Motion::System => system.has_less_motion,
                Motion::Reduced => true,
                Motion::Full => false,
            },
            text_scale: f64::from(settings.appearance.text_size.percent()) / 100.0,
            accent: Tokens::of(accent::base(settings.appearance.accent, system.accent, dark), dark),
            contrast_theme: system.theme,
        }
    }
}

impl Default for Look {
    fn default() -> Self {
        Self::of(Appearance::default(), &Settings::default())
    }
}

fn change_text_size(change: impl FnOnce(u16) -> u16) {
    desk::change_settings(|settings| {
        let size = &mut settings.appearance.text_size;
        *size = TextSize::new(change(size.percent()));
    });
}

pub(crate) fn larger_text() {
    change_text_size(|percent| percent.saturating_add(STEP));
}

pub(crate) fn smaller_text() {
    change_text_size(|percent| percent.saturating_sub(STEP));
}

pub(crate) fn usual_text() {
    change_text_size(|_| TextSize::default().percent());
}

/// Which of the three commands for the size of text make sense at `size`.
pub(crate) fn text_commands(size: TextSize) -> [(CommandId, State); 3] {
    let state = |is_on: bool, reason: &str| if is_on { State::on() } else { State::off(reason) };
    [
        (CommandId::TextLarger, state(size.percent() < TextSize::LARGEST, "Text is as large as it gets")),
        (CommandId::TextSmaller, state(size.percent() > TextSize::SMALLEST, "Text is as small as it gets")),
        (CommandId::TextUsual, state(size != TextSize::default(), "Text has its usual size")),
    ]
}

#[cfg(test)]
mod tests {
    use asya_for_git_system::appearance::Rgb;

    use super::*;

    fn settings(change: impl FnOnce(&mut Settings)) -> Settings {
        let mut settings = Settings::default();
        change(&mut settings);
        settings
    }

    #[test]
    fn the_users_word_counts_before_the_systems() {
        let dark = Appearance { scheme: Scheme::Dark, has_less_motion: true, ..Appearance::default() };
        assert!(Look::of(dark, &Settings::default()).dark);
        assert!(!Look::of(Appearance::default(), &Settings::default()).dark, "a system that says nothing is light");
        assert!(!Look::of(dark, &settings(|all| all.appearance.theme = Theme::Light)).dark);
        assert!(Look::of(Appearance::default(), &settings(|all| all.appearance.theme = Theme::Dark)).dark);
        assert!(Look::of(dark, &Settings::default()).reduce_motion);
        assert!(!Look::of(dark, &settings(|all| all.accessibility.motion = Motion::Full)).reduce_motion);
        assert!(Look::of(Appearance::default(), &settings(|all| all.accessibility.motion = Motion::Reduced)).reduce_motion);
    }

    #[test]
    fn a_contrast_theme_says_itself_whether_it_is_dark() {
        let colour = |part| Rgb { red: part, green: part, blue: part };
        let theme = |ground, text| ContrastTheme {
            window: colour(ground),
            text: colour(text),
            link: colour(text),
            disabled: colour(text),
            selection: colour(text),
            selected_text: colour(ground),
            button: colour(ground),
            button_text: colour(text),
        };
        let light = settings(|all| all.appearance.theme = Theme::Light);
        assert!(Look::of(Appearance { theme: Some(theme(0, 255)), ..Appearance::default() }, &light).dark);
        assert!(!Look::of(Appearance { theme: Some(theme(255, 0)), ..Appearance::default() }, &light).dark);
    }

    #[test]
    fn the_size_of_text_is_a_factor() {
        let large = settings(|all| all.appearance.text_size = TextSize::new(150));
        assert!((Look::of(Appearance::default(), &large).text_scale - 1.5).abs() < f64::EPSILON);
    }

    #[test]
    fn text_stops_growing_at_its_limits() {
        let on = |percent| text_commands(TextSize::new(percent)).map(|(_, state)| state.is_on());
        assert_eq!(on(100), [true, true, false]);
        assert_eq!(on(TextSize::LARGEST), [false, true, true]);
        assert_eq!(on(TextSize::SMALLEST), [true, false, true]);
    }
}
