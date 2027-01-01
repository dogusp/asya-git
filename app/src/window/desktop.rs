//! What a Linux desktop is set to for title bars: which buttons there are, on which side, and what a double click does. Desktops without GNOME's
//! settings answer for them too, KDE Plasma among them; one that does not answer has the usual.

use futures_util::StreamExt as _;
use zbus::{Connection, OwnedVariant, Proxy, Variant};

use super::buttons::{self, DoubleClick, Layout};

const SETTINGS: &str = "org.gnome.desktop.wm.preferences";
const LAYOUT: &str = "button-layout";
const DOUBLE_CLICK: &str = "action-double-click-titlebar";

/// Asks, and hears of changes as long as the app runs.
pub(crate) async fn follow() {
    if let Err(error) = follow_portal().await {
        tracing::debug!(%error, "the desktop does not say how its title bars are");
    }
}

async fn follow_portal() -> zbus::Result<()> {
    let bus = Connection::session().await?;
    let portal =
        Proxy::new(&bus, "org.freedesktop.portal.Desktop", "/org/freedesktop/portal/desktop", "org.freedesktop.portal.Settings").await?;
    // Before asking, so that no change is missed.
    let mut changes = portal.receive_signal("SettingChanged").await?;
    for name in [LAYOUT, DOUBLE_CLICK] {
        // A desktop may have one of the two.
        if let Ok(value) = read(&portal, name).await {
            take(name, &value);
        }
    }
    while let Some(change) = changes.next().await {
        let body = change.body();
        if let Ok((space, name, value)) = body.deserialize::<(String, String, OwnedVariant)>()
            && space == SETTINGS
        {
            take(&name, &value);
        }
    }
    Ok(())
}

async fn read(portal: &Proxy<'_>, name: &str) -> zbus::Result<OwnedVariant> {
    match portal.call("ReadOne", &(SETTINGS, name)).await {
        // Portals before 2023 have only this one, which packs the value twice.
        Err(zbus::Error::MethodError(..)) => portal.call("Read", &(SETTINGS, name)).await,
        answer => answer,
    }
}

fn text<'a>(value: &'a Variant<'a>) -> Option<&'a str> {
    match value {
        Variant::Str(text) => Some(text.as_str()),
        Variant::Variant(inner) => text(inner),
        _ => None,
    }
}

fn take(name: &str, value: &Variant<'_>) {
    let Some(text) = text(value) else { return };
    buttons::change(|buttons| match name {
        LAYOUT => buttons.layout = Layout::from_gnome(text).unwrap_or_default(),
        DOUBLE_CLICK => buttons.double_click = DoubleClick::from_gnome(text),
        _ => {}
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_value_is_read_however_often_it_is_packed() {
        let once = Variant::from(":close");
        assert_eq!(text(&once), Some(":close"));
        let twice = Variant::Variant(Box::new(Variant::Variant(Box::new(Variant::from(":close")))));
        assert_eq!(text(&twice), Some(":close"));
        assert_eq!(text(&Variant::from(7_u32)), None);
    }
}
