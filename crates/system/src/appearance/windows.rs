//! Windows' `UISettings`. It tells of every change of colours, the switch to a contrast theme among them.
#![allow(clippy::unused_async, reason = "the same interface waits on another system")]

use tokio::sync::watch;
use windows::{
    Foundation::TypedEventHandler,
    UI::{
        Color,
        ViewManagement::{AccessibilitySettings, UIColorType, UIElementType, UISettings},
    },
    core::Result,
};

use super::{Appearance, ContrastTheme, Rgb, Scheme, tell};

/// What the changes come from. They stop when it is dropped.
#[derive(Debug)]
pub(super) struct Source(#[expect(dead_code, reason = "it is held to be dropped")] Option<Listening>);

#[derive(Debug)]
struct Listening {
    settings: UISettings,
    colours: i64,
    animations: i64,
}

impl Drop for Listening {
    fn drop(&mut self) {
        // Nothing can be done if Windows does not let go, and a call that still comes only finds nobody listening.
        let _ = self.settings.RemoveColorValuesChanged(self.colours);
        let _ = self.settings.RemoveAnimationsEnabledChanged(self.animations);
    }
}

pub(super) async fn follow(sender: watch::Sender<Appearance>) -> Source {
    match listen(sender) {
        Ok(listening) => Source(Some(listening)),
        Err(error) => {
            tracing::info!(%error, "Windows says nothing about its look");
            Source(None)
        }
    }
}

fn listen(sender: watch::Sender<Appearance>) -> Result<Listening> {
    let settings = UISettings::new()?;
    let for_animations = sender.clone();
    let colours = settings.ColorValuesChanged(&TypedEventHandler::new(move |_, _| {
        read_and_tell(&sender);
        Ok(())
    }))?;
    read_and_tell(&for_animations);
    let animations = settings.AnimationsEnabledChanged(&TypedEventHandler::new(move |_, _| {
        read_and_tell(&for_animations);
        Ok(())
    }))?;
    Ok(Listening { settings, colours, animations })
}

fn read_and_tell(sender: &watch::Sender<Appearance>) {
    match read() {
        Ok(appearance) => tell(sender, appearance),
        Err(error) => tracing::info!(%error, "the look of Windows can't be read"),
    }
}

fn read() -> Result<Appearance> {
    // New each time: the one that tells of a change can still hold what was before.
    let settings = UISettings::new()?;
    let has_theme = AccessibilitySettings::new()?.HighContrast()?;
    let background = settings.GetColorValue(UIColorType::Background)?;
    Ok(Appearance {
        scheme: if is_dark(background) { Scheme::Dark } else { Scheme::Light },
        accent: Some(rgb(settings.GetColorValue(UIColorType::Accent)?)),
        has_more_contrast: has_theme,
        has_less_motion: !settings.AnimationsEnabled()?,
        theme: if has_theme { Some(theme(&settings)?) } else { None },
    })
}

fn theme(settings: &UISettings) -> Result<ContrastTheme> {
    let of = |element| settings.UIElementColor(element).map(rgb);
    Ok(ContrastTheme {
        window: of(UIElementType::Window)?,
        text: of(UIElementType::WindowText)?,
        link: of(UIElementType::Hotlight)?,
        disabled: of(UIElementType::GrayText)?,
        selection: of(UIElementType::Highlight)?,
        selected_text: of(UIElementType::HighlightText)?,
        button: of(UIElementType::ButtonFace)?,
        button_text: of(UIElementType::ButtonText)?,
    })
}

fn rgb(colour: Color) -> Rgb {
    Rgb { red: colour.R, green: colour.G, blue: colour.B }
}

/// By how bright the eye sees it; the weights are those of Microsoft's own example.
fn is_dark(colour: Color) -> bool {
    5 * u32::from(colour.G) + 2 * u32::from(colour.R) + u32::from(colour.B) <= 8 * 128
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dark_is_told_from_light() {
        let grey = |value| Color { A: 255, R: value, G: value, B: value };
        assert!(is_dark(grey(0)) && is_dark(grey(32)));
        assert!(!is_dark(grey(255)) && !is_dark(grey(200)));
    }

    #[tokio::test]
    async fn windows_answers() {
        let following = super::super::follow().await;
        assert_ne!(following.now().scheme, Scheme::Unknown);
    }
}
