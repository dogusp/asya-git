//! The window's buttons where we draw them: which there are and on which side, as the desktop has it, and how the maximise button looks while
//! Windows 11 has the pointer over it.

use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::desk::{self, News};

/// A button of the window, by the name QML has for it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Minimise,
    Maximise,
    Close,
}

impl Button {
    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Minimise => "minimise",
            Self::Maximise => "maximise",
            Self::Close => "close",
        }
    }
}

/// Which buttons stand where, from left to right.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Layout {
    pub(crate) left: Vec<Button>,
    pub(crate) right: Vec<Button>,
}

impl Default for Layout {
    fn default() -> Self {
        Self { left: Vec::new(), right: vec![Button::Minimise, Button::Maximise, Button::Close] }
    }
}

impl Layout {
    /// From GNOME's way to write it, which the settings portal of every desktop has: `close:minimize,maximize`. What we have no button for is
    /// left out. None if it is no such text.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code, reason = "only a Linux desktop says it; the others have one way"))]
    pub(crate) fn from_gnome(text: &str) -> Option<Self> {
        let (left, right) = text.split_once(':')?;
        let mut seen = Vec::new();
        let mut side = |text: &str| -> Vec<Button> {
            let known = text.split(',').filter_map(|name| match name.trim() {
                "minimize" => Some(Button::Minimise),
                "maximize" => Some(Button::Maximise),
                "close" => Some(Button::Close),
                _ => None,
            });
            known
                .filter(|button| {
                    let is_new = !seen.contains(button);
                    seen.push(*button);
                    is_new
                })
                .collect()
        };
        Some(Self { left: side(left), right: side(right) })
    }
}

/// What a double click on the title bar does.
#[cfg_attr(not(target_os = "linux"), allow(dead_code, reason = "only a Linux desktop says it; the others have one way"))]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum DoubleClick {
    #[default]
    Maximise,
    Minimise,
    Menu,
    Nothing,
}

impl DoubleClick {
    /// From GNOME's word. What only some window managers can do counts as the usual.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code, reason = "only a Linux desktop says it; the others have one way"))]
    pub(crate) fn from_gnome(word: &str) -> Self {
        match word {
            "minimize" => Self::Minimise,
            "menu" => Self::Menu,
            "none" => Self::Nothing,
            _ => Self::Maximise,
        }
    }

    pub(crate) const fn name(self) -> &'static str {
        match self {
            Self::Maximise => "maximise",
            Self::Minimise => "minimise",
            Self::Menu => "menu",
            Self::Nothing => "nothing",
        }
    }
}

/// What Windows tells of the pointer and our maximise button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Heard {
    Over,
    Away,
    Press,
    Release,
}

impl Heard {
    /// As `shims/frame_windows.cpp` numbers them.
    pub(crate) const fn from_number(number: i32) -> Option<Self> {
        match number {
            0 => Some(Self::Over),
            1 => Some(Self::Away),
            2 => Some(Self::Press),
            3 => Some(Self::Release),
            _ => None,
        }
    }
}

/// How the maximise button looks while the system has the pointer.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Held {
    pub(crate) is_over: bool,
    pub(crate) is_down: bool,
}

impl Held {
    /// How it looks then, and whether it was clicked: pressed and let go without leaving it in between.
    fn after(self, heard: Heard) -> (Self, bool) {
        match heard {
            Heard::Over => (Self { is_over: true, ..self }, false),
            Heard::Away => (Self::default(), false),
            Heard::Press => (Self { is_over: true, is_down: true }, false),
            Heard::Release => (Self { is_over: true, is_down: false }, self.is_down),
        }
    }
}

/// All of it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Buttons {
    pub(crate) layout: Layout,
    pub(crate) double_click: DoubleClick,
    pub(crate) maximise: Held,
    /// How often it was clicked through the system. Whoever sees a higher number does it.
    pub(crate) clicks: i32,
    /// The room a Mac's own buttons take. None as long as it was not measured.
    pub(crate) mac_room: Option<i32>,
}

static BUTTONS: Mutex<Option<Buttons>> = Mutex::new(None);

fn all() -> MutexGuard<'static, Option<Buttons>> {
    BUTTONS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn now() -> Buttons {
    all().get_or_insert_default().clone()
}

pub(crate) fn change(change: impl FnOnce(&mut Buttons)) {
    let mut all = all();
    let buttons = all.get_or_insert_default();
    let before = buttons.clone();
    change(buttons);
    let is_other = *buttons != before;
    drop(all);
    if is_other {
        desk::news().tell(&News::Frame);
    }
}

pub(crate) fn heard(heard: Heard) {
    change(|buttons| {
        let (held, is_clicked) = buttons.maximise.after(heard);
        buttons.maximise = held;
        buttons.clicks = buttons.clicks.wrapping_add(i32::from(is_clicked));
    });
}

/// The buttons of a Mac end so far from the left edge; below zero while there are none, in full screen.
pub(crate) fn measured(end: f64) {
    change(|buttons| buttons.mac_room = mac_room(end));
}

/// A place where no Mac has its buttons is not believed.
#[allow(clippy::cast_possible_truncation, reason = "a whole number up to 200")]
fn mac_room(end: f64) -> Option<i32> {
    match end {
        ..0.0 => Some(0),
        1.0..=200.0 => Some(end.ceil() as i32),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_desktop_says_which_buttons_there_are() {
        use Button::{Close, Maximise, Minimise};
        let layout = |text| Layout::from_gnome(text).map(|layout| (layout.left, layout.right));
        assert_eq!(layout(":minimize,maximize,close"), Some((vec![], vec![Minimise, Maximise, Close])));
        assert_eq!(layout("close,maximize:"), Some((vec![Close, Maximise], vec![])));
        // GNOME's own first setting.
        assert_eq!(layout("appmenu:close"), Some((vec![], vec![Close])));
        assert_eq!(layout("close:close, minimize"), Some((vec![Close], vec![Minimise])));
        // A tiling desktop has none.
        assert_eq!(layout(":"), Some((vec![], vec![])));
        assert_eq!(layout("close"), None);
    }

    #[test]
    fn a_double_click_does_what_the_desktop_says() {
        for (word, name) in
            [("toggle-maximize", "maximise"), ("minimize", "minimise"), ("none", "nothing"), ("menu", "menu"), ("toggle-shade", "maximise")]
        {
            assert_eq!(DoubleClick::from_gnome(word).name(), name);
        }
    }

    #[test]
    fn a_click_is_a_press_and_a_release_without_leaving() {
        use Heard::{Away, Over, Press, Release};
        let after = |all: &[Heard]| {
            all.iter().fold((Held::default(), 0), |(held, clicks), heard| {
                let (held, is_clicked) = held.after(*heard);
                (held, clicks + i32::from(is_clicked))
            })
        };
        let (over, down) = (Held { is_over: true, is_down: false }, Held { is_over: true, is_down: true });
        assert_eq!(after(&[Over, Press, Over]), (down, 0));
        assert_eq!(after(&[Over, Press, Release]), (over, 1));
        assert_eq!(after(&[Press, Release, Press, Release]), (over, 2));
        assert_eq!(after(&[Over, Press, Away, Over, Release]), (over, 0));
        assert_eq!(after(&[Over, Away, Away]), (Held::default(), 0));
        assert!((0..4).all(|number| Heard::from_number(number).is_some()) && Heard::from_number(4).is_none());
    }

    #[test]
    fn a_macs_buttons_are_measured_or_guessed() {
        assert_eq!([mac_room(68.5), mac_room(-1.0)], [Some(69), Some(0)]);
        assert_eq!([mac_room(0.0), mac_room(900.0), mac_room(f64::NAN)], [None; 3]);
    }
}
