//! What the user chose for the whole desktop and what an application should follow: dark or light, the accent colour, stronger contrast, less
//! motion. Read once, and then each time it changes.
//!
//! | System | File | Asked |
//! | --- | --- | --- |
//! | Linux | `linux.rs` | the settings portal, in and out of a sandbox |
//! | Windows | `windows.rs` | `UISettings`, with the colours of a contrast theme |
//! | macOS | `macos.rs` | AppKit |

use tokio::sync::watch;

#[cfg(target_os = "linux")]
#[path = "appearance/linux.rs"]
mod here;
#[cfg(target_os = "macos")]
#[path = "appearance/macos.rs"]
mod here;
#[cfg(windows)]
#[path = "appearance/windows.rs"]
mod here;

/// A colour, without transparency.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rgb {
    /// Red.
    pub red: u8,
    /// Green.
    pub green: u8,
    /// Blue.
    pub blue: u8,
}

impl Rgb {
    /// From parts between 0 and 1. A part outside of it is how a desktop says that there is no colour.
    #[cfg(any(test, target_os = "linux", target_os = "macos"))]
    fn from_parts(parts: [f64; 3]) -> Option<Self> {
        if !parts.iter().all(|part| (0.0..=1.0).contains(part)) {
            return None;
        }
        #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss, reason = "between 0 and 255 by the line above")]
        let [red, green, blue] = parts.map(|part| (part * 255.0).round() as u8);
        Some(Self { red, green, blue })
    }
}

/// Dark or light.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Scheme {
    /// The system does not say.
    #[default]
    Unknown,
    /// Dark text on light.
    Light,
    /// Light text on dark.
    Dark,
}

/// The colours of a contrast theme of Windows. The user chose each of them because they can read it, so they stand in the place of ours.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ContrastTheme {
    /// Behind everything.
    pub window: Rgb,
    /// Text on it.
    pub text: Rgb,
    /// Links.
    pub link: Rgb,
    /// Text of what can't be used now.
    pub disabled: Rgb,
    /// Behind what is chosen.
    pub selection: Rgb,
    /// Text on that.
    pub selected_text: Rgb,
    /// Behind a button.
    pub button: Rgb,
    /// Text on a button.
    pub button_text: Rgb,
}

/// What the desktop is set to.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Appearance {
    /// Dark or light.
    pub scheme: Scheme,
    /// The user's accent colour, where the system has one.
    pub accent: Option<Rgb>,
    /// Stronger contrast is wished for.
    pub has_more_contrast: bool,
    /// Less motion is wished for.
    pub has_less_motion: bool,
    /// The contrast theme that is on (Windows).
    pub theme: Option<ContrastTheme>,
}

/// The desktop's settings, and their changes until this is dropped.
#[derive(Debug)]
pub struct Following {
    values: watch::Receiver<Appearance>,
    _source: here::Source,
}

impl Following {
    /// What the desktop is set to now.
    #[must_use]
    pub fn now(&self) -> Appearance {
        *self.values.borrow()
    }

    /// Waits for the next change, and what it is then. `None`: there will be no more, as the desktop can't be asked any longer.
    pub async fn changed(&mut self) -> Option<Appearance> {
        self.values.changed().await.ok()?;
        Some(*self.values.borrow_and_update())
    }
}

/// Asks the desktop, and listens from then on. A desktop that does not answer at once is not waited for: what it says comes as a change, so that
/// no window waits for it.
///
/// On a Mac this is called on the main thread's side of the start, as its changes come through the application's own loop.
pub async fn follow() -> Following {
    let (sender, values) = watch::channel(Appearance::default());
    let source = here::follow(sender).await;
    Following { values, _source: source }
}

/// Hands on `appearance` if it is another one.
fn tell(sender: &watch::Sender<Appearance>, appearance: Appearance) {
    sender.send_if_modified(|known| {
        let is_other = *known != appearance;
        *known = appearance;
        is_other
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_colour_is_made_of_parts_or_there_is_none() {
        assert_eq!(Rgb::from_parts([0.0, 0.5, 1.0]), Some(Rgb { red: 0, green: 128, blue: 255 }));
        for parts in [[-1.0, 0.0, 0.0], [0.0, 1.01, 0.0], [0.0, 0.0, f64::NAN]] {
            assert_eq!(Rgb::from_parts(parts), None);
        }
    }

    #[tokio::test]
    async fn only_a_real_change_is_told() {
        let (sender, mut values) = watch::channel(Appearance::default());
        tell(&sender, Appearance::default());
        assert!(!values.has_changed().unwrap());
        tell(&sender, Appearance { scheme: Scheme::Dark, ..Appearance::default() });
        assert!(values.has_changed().unwrap());
        assert_eq!(values.borrow_and_update().scheme, Scheme::Dark);
    }
}
