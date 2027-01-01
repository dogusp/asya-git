//! The settings portal (<https://flatpak.github.io/xdg-desktop-portal/docs/doc-org.freedesktop.portal.Settings.html>).
//!
//! Less motion has a key of its own there only in new desktops. For others the desktop's own switch is read, through the same portal.

use std::{collections::HashMap, time::Duration};

use futures_util::StreamExt as _;
use tokio::{
    sync::{oneshot, watch},
    task::JoinHandle,
};
use zbus::{Connection, OwnedVariant, Variant};

use super::{Appearance, Rgb, Scheme, tell};
use crate::linux::{portal, session_bus};

const SETTINGS: &str = "org.freedesktop.portal.Settings";
const APPEARANCE: &str = "org.freedesktop.appearance";
const GNOME: &str = "org.gnome.desktop.interface";
const PLASMA: &str = "org.kde.kdeglobals.KDE";

/// How long a start waits for the desktop. A portal that runs answers in a few milliseconds; one that has to be started first is not waited for.
const PATIENCE: Duration = Duration::from_millis(500);

/// The task that listens.
#[derive(Debug)]
pub(super) struct Source(JoinHandle<()>);

impl Drop for Source {
    fn drop(&mut self) {
        self.0.abort();
    }
}

pub(super) async fn follow(sender: watch::Sender<Appearance>) -> Source {
    let desktop = Desktop::of(&std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default());
    let (read, first) = oneshot::channel();
    let task = tokio::spawn(async move {
        let listened = match session_bus().await {
            Ok(bus) => listen(&bus, desktop, &sender, read).await,
            Err(error) => Err(error),
        };
        if let Err(error) = listened {
            tracing::info!(%error, "the desktop says nothing about its look");
        }
    });
    // An error is an answer, too: it drops the other end.
    let _ = tokio::time::timeout(PATIENCE, first).await;
    Source(task)
}

/// Whose switch for less motion counts. Both may be there, one of them left over.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Desktop {
    Plasma,
    Other,
}

impl Desktop {
    /// From `XDG_CURRENT_DESKTOP`, a list with `:`.
    fn of(names: &str) -> Self {
        if names.split(':').any(|name| name.eq_ignore_ascii_case("KDE")) { Self::Plasma } else { Self::Other }
    }
}

/// The settings by group and name.
type Known = HashMap<String, HashMap<String, OwnedVariant>>;

/// Reads all and then follows the changes, until the bus is gone.
async fn listen(bus: &Connection, desktop: Desktop, sender: &watch::Sender<Appearance>, read: oneshot::Sender<()>) -> zbus::Result<()> {
    let settings = portal::part(bus, SETTINGS).await?;
    // Listened for before it is read, so that nothing changes in between.
    let mut changes = settings.receive_signal("SettingChanged").await?;
    let mut owners = settings.receive_owner_changed().await?;
    let mut known = read_all(&settings).await;
    tell(sender, look(&known, desktop));
    // Nobody waits any more if it took long.
    let _ = read.send(());
    loop {
        tokio::select! {
            change = changes.next() => {
                let Some(change) = change else { return Ok(()) };
                let Ok((group, name, value)) = change.body().deserialize::<(String, String, OwnedVariant)>() else { continue };
                if [APPEARANCE, GNOME, PLASMA].contains(&group.as_str()) {
                    known.entry(group).or_default().insert(name, value);
                }
            }
            owner = owners.next() => match owner {
                // A portal that started again may have been told something else meanwhile.
                Some(Some(_)) => known = read_all(&settings).await,
                // What it said last still holds.
                Some(None) => {}
                None => return Ok(()),
            },
        }
        tell(sender, look(&known, desktop));
    }
}

async fn read_all(settings: &zbus::Proxy<'_>) -> Known {
    settings.call("ReadAll", &(vec![APPEARANCE, GNOME, PLASMA],)).await.unwrap_or_else(|error: zbus::Error| {
        tracing::info!(%error, "the desktop's settings can't be read");
        Known::new()
    })
}

fn look(known: &Known, desktop: Desktop) -> Appearance {
    let of = |group: &str, name: &str| known.get(group)?.get(name).map(plain);
    let number = |name| of(APPEARANCE, name).and_then(|value| u32::try_from(value).ok());
    let scheme = match number("color-scheme") {
        Some(1) => Scheme::Dark,
        // Nothing preferred is what a desktop says that is light.
        Some(0 | 2) => Scheme::Light,
        _ => Scheme::Unknown,
    };
    let has_less_motion = match (number("reduced-motion"), desktop) {
        (Some(motion), _) => motion == 1,
        (None, Desktop::Plasma) => of(PLASMA, "AnimationDurationFactor").and_then(factor) == Some(0.0),
        (None, Desktop::Other) => of(GNOME, "enable-animations").and_then(|value| bool::try_from(value).ok()) == Some(false),
    };
    Appearance {
        scheme,
        accent: of(APPEARANCE, "accent-color").and_then(colour),
        has_more_contrast: number("contrast") == Some(1),
        has_less_motion,
        theme: None,
    }
}

/// Some portals wrap a value once more.
fn plain(value: &OwnedVariant) -> &Variant<'static> {
    let mut value: &Variant<'static> = value;
    while let Variant::Variant(inner) = value {
        value = inner;
    }
    value
}

fn colour(value: &Variant<'_>) -> Option<Rgb> {
    let Variant::Structure(parts) = value else { return None };
    let [Variant::F64(red), Variant::F64(green), Variant::F64(blue)] = parts.fields() else { return None };
    Rgb::from_parts([*red, *green, *blue])
}

/// Plasma's portal gives its settings as text.
fn factor(value: &Variant<'_>) -> Option<f64> {
    match value {
        Variant::Str(text) => text.as_str().trim().parse().ok(),
        Variant::F64(number) => Some(*number),
        Variant::I32(number) => Some(f64::from(*number)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use zbus::interface;

    use super::{super::Following, *};
    use crate::linux::test_bus::TestBus;

    fn owned<'a>(value: impl Into<Variant<'a>>) -> OwnedVariant {
        value.into().try_into_owned().unwrap()
    }

    fn known(settings: &[(&str, &str, OwnedVariant)]) -> Known {
        let mut known = Known::new();
        for (group, name, value) in settings {
            known.entry((*group).to_owned()).or_default().insert((*name).to_owned(), value.try_clone().unwrap());
        }
        known
    }

    #[test]
    fn a_desktop_that_says_nothing_is_unknown() {
        assert_eq!(look(&Known::new(), Desktop::Other), Appearance::default());
    }

    #[test]
    fn every_setting_is_read() {
        let known = known(&[
            (APPEARANCE, "color-scheme", owned(1_u32)),
            (APPEARANCE, "accent-color", owned((1.0_f64, 0.0_f64, 0.2_f64))),
            (APPEARANCE, "contrast", owned(1_u32)),
            (APPEARANCE, "reduced-motion", owned(1_u32)),
        ]);
        let expected = Appearance {
            scheme: Scheme::Dark,
            accent: Some(Rgb { red: 255, green: 0, blue: 51 }),
            has_more_contrast: true,
            has_less_motion: true,
            theme: None,
        };
        assert_eq!(look(&known, Desktop::Other), expected);
    }

    #[test]
    fn values_that_are_none_are_passed_over() {
        let known = known(&[
            (APPEARANCE, "color-scheme", owned("dark")),
            (APPEARANCE, "accent-color", owned((-1.0_f64, -1.0_f64, -1.0_f64))),
            (APPEARANCE, "contrast", owned(7_u32)),
            (GNOME, "enable-animations", owned("false")),
        ]);
        assert_eq!(look(&known, Desktop::Other), Appearance::default());
    }

    #[test]
    fn the_motion_of_the_desktop_that_runs_counts() {
        let of = |settings, desktop| look(&known(settings), desktop).has_less_motion;
        let both = [(GNOME, "enable-animations", owned(false)), (PLASMA, "AnimationDurationFactor", owned("1"))];
        assert!(of(&both, Desktop::Other) && !of(&both, Desktop::Plasma));
        let off = [(PLASMA, "AnimationDurationFactor", owned("0"))];
        assert!(of(&off, Desktop::Plasma) && !of(&off, Desktop::Other));
        // The common key comes first.
        let common = [(APPEARANCE, "reduced-motion", owned(0_u32)), (GNOME, "enable-animations", owned(false))];
        assert!(!of(&common, Desktop::Other));
        assert_eq!((Desktop::of("KDE"), Desktop::of("ubuntu:GNOME")), (Desktop::Plasma, Desktop::Other));
    }

    /// A stand-in whose colour scheme is `0`.
    struct Settings(u32);

    #[interface(name = "org.freedesktop.portal.Settings")]
    impl Settings {
        #[allow(clippy::needless_pass_by_value, reason = "zbus gives what it has read")]
        fn read_all(&self, groups: Vec<String>) -> Known {
            assert!(groups.contains(&APPEARANCE.to_owned()));
            known(&[(APPEARANCE, "color-scheme", owned(self.0))])
        }
    }

    async fn portal(bus: &TestBus, scheme: u32) -> Connection {
        let portal = zbus::connection::Builder::address(bus.address.as_str());
        portal.serve_at(portal::PATH, Settings(scheme)).name(portal::NAME).build().await.unwrap()
    }

    #[tokio::test]
    async fn changes_come_and_a_portal_that_starts_again_is_read_again() {
        let bus = TestBus::start().await;
        let first = portal(&bus, 2).await;
        let us = bus.connect().await;
        let (sender, values) = watch::channel(Appearance::default());
        let (read, was_read) = oneshot::channel();
        let task = tokio::spawn(async move { listen(&us, Desktop::Other, &sender, read).await });
        let mut following = Following { values, _source: Source(tokio::spawn(async {})) };
        was_read.await.unwrap();
        assert_eq!(following.now().scheme, Scheme::Light);
        following.values.mark_unchanged();
        let change = (APPEARANCE, "color-scheme", Variant::from(1_u32));
        first.emit_signal(None::<&str>, portal::PATH, SETTINGS, "SettingChanged", &change).await.unwrap();
        assert_eq!(following.changed().await.unwrap().scheme, Scheme::Dark);
        first.close().await.unwrap();
        let second = portal(&bus, 0).await;
        assert_eq!(following.changed().await.unwrap().scheme, Scheme::Light);
        drop(second);
        task.abort();
    }

    #[tokio::test]
    async fn without_a_portal_nothing_is_known() {
        let bus = TestBus::start().await;
        let us = bus.connect().await;
        let (sender, values) = watch::channel(Appearance::default());
        let (read, was_read) = oneshot::channel();
        let task = tokio::spawn(async move { listen(&us, Desktop::Other, &sender, read).await });
        was_read.await.unwrap();
        assert_eq!(*values.borrow(), Appearance::default());
        task.abort();
    }
}
