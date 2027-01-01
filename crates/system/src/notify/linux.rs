//! `org.freedesktop.Notifications` (<https://specifications.freedesktop.org/notification-spec/latest/>), and in Flatpak the notification portal.

use std::{collections::HashMap, sync::Arc};

use futures_util::StreamExt as _;
use tokio::{
    sync::{Mutex, mpsc},
    task::JoinHandle,
};
use zbus::{Connection, Message, OwnedVariant, Proxy, Variant};

use super::{Click, NotShown, Notice, REMEMBERED, click, escaped};
use crate::{
    APP_ID,
    linux::{is_absent, is_flatpak, portal, session_bus},
};

const NAME: &str = "org.freedesktop.Notifications";
const PATH: &str = "/org/freedesktop/Notifications";
const PORTAL: &str = "org.freedesktop.portal.Notification";

/// What a click on the notification itself is called in the standard.
const DEFAULT: &str = "default";
/// The same for the portal, in our own words. Without `app.` before it, it comes back as a signal.
const OPEN: &str = "open";

#[derive(Debug)]
pub(super) struct Center(Option<Desk>);

#[derive(Debug)]
enum Desk {
    Server(Server),
    Portal(Portal),
}

impl Center {
    pub(super) async fn open(clicked: mpsc::Sender<Click>) -> Self {
        let opened = match session_bus().await {
            Ok(bus) if is_flatpak() => Portal::open(&bus, clicked).await.map(Desk::Portal),
            Ok(bus) => Server::open(&bus, clicked).await.map(Desk::Server),
            Err(error) => Err(error),
        };
        Self(opened.inspect_err(|error| tracing::info!(%error, "there are no notifications")).ok())
    }

    pub(super) async fn show(&self, notice: &Notice) -> Result<(), NotShown> {
        match &self.0 {
            Some(Desk::Server(server)) => server.show(notice).await,
            Some(Desk::Portal(portal)) => portal.show(notice).await,
            None => return Err(NotShown::Unavailable),
        }
        .map_err(|error| if is_absent(&error) { NotShown::Unavailable } else { NotShown::Other(error.to_string()) })
    }

    pub(super) async fn withdraw(&self, id: &str) {
        let done = match &self.0 {
            Some(Desk::Server(server)) => server.withdraw(id).await,
            Some(Desk::Portal(portal)) => portal.withdraw(id).await,
            None => Ok(()),
        };
        if let Err(error) = done {
            tracing::debug!(%error, "a notification was not taken away");
        }
    }
}

/// A task that ends with this.
#[derive(Debug)]
struct Task(JoinHandle<()>);

impl Drop for Task {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// What the notification server that runs now knows of us. It numbers notifications, and a new server begins again.
#[derive(Debug, Default)]
struct Shown {
    /// Our ids with its numbers, the oldest first.
    numbers: Vec<(String, u32)>,
    /// Tokens that came for a click that is still to come.
    tokens: HashMap<u32, String>,
    /// Whether it reads markup; `None` before it was asked.
    has_markup: Option<bool>,
}

#[derive(Debug)]
struct Server {
    proxy: Proxy<'static>,
    /// Held during a call, so that no answer to a notification is looked at before its number is known.
    shown: Arc<Mutex<Shown>>,
    _listener: Task,
}

impl Server {
    async fn open(bus: &Connection, clicked: mpsc::Sender<Click>) -> zbus::Result<Self> {
        let proxy: Proxy<'static> = Proxy::new(bus, NAME, PATH, NAME).await?;
        let shown = Arc::new(Mutex::new(Shown::default()));
        // One stream for all, as the token of a click comes just before the click.
        let mut signals = proxy.receive_all_signals().await?;
        let mut owners = proxy.receive_owner_changed().await?;
        let listening = Arc::clone(&shown);
        let listener = tokio::spawn(async move {
            loop {
                tokio::select! {
                    biased;
                    owner = owners.next() => match owner {
                        Some(_) => *listening.lock().await = Shown::default(),
                        None => return,
                    },
                    signal = signals.next() => match signal {
                        Some(signal) => listening.lock().await.hear(&signal, &clicked),
                        None => return,
                    },
                }
            }
        });
        Ok(Self { proxy, shown, _listener: Task(listener) })
    }

    async fn show(&self, notice: &Notice) -> zbus::Result<()> {
        let mut shown = self.shown.lock().await;
        let has_markup = if let Some(has_markup) = shown.has_markup {
            has_markup
        } else {
            let can: Vec<String> = self.proxy.call("GetCapabilities", &()).await?;
            *shown.has_markup.insert(can.iter().any(|one| one == "body-markup"))
        };
        let text = if has_markup { escaped(&notice.text) } else { notice.text.clone() };
        let before = shown.numbers.iter().find(|(id, _)| *id == notice.id).map_or(0, |(_, number)| *number);
        let hints = HashMap::from([("desktop-entry", Variant::from(APP_ID))]);
        let body = ("Asya for Git", before, APP_ID, notice.title.as_str(), text, vec![DEFAULT, "Open"], hints, -1_i32);
        let number: u32 = self.proxy.call("Notify", &body).await?;
        shown.numbers.retain(|(id, _)| *id != notice.id);
        if shown.numbers.len() == REMEMBERED {
            shown.numbers.remove(0);
        }
        shown.numbers.push((notice.id.clone(), number));
        Ok(())
    }

    async fn withdraw(&self, id: &str) -> zbus::Result<()> {
        let mut shown = self.shown.lock().await;
        let Some(at) = shown.numbers.iter().position(|(one, _)| one == id) else {
            return Ok(());
        };
        let (_, number) = shown.numbers.remove(at);
        self.proxy.call_method("CloseNotification", &(number,)).await.map(drop)
    }
}

impl Shown {
    fn id_of(&self, number: u32) -> Option<String> {
        self.numbers.iter().find(|(_, one)| *one == number).map(|(id, _)| id.clone())
    }

    /// The server tells everybody of everything, so most of it is about notifications of others.
    fn hear(&mut self, signal: &Message, clicked: &mpsc::Sender<Click>) {
        let (header, body) = (signal.header(), signal.body());
        match header.member().map(zbus::names::MemberName::as_str) {
            Some("ActivationToken") => {
                let Ok((number, token)) = body.deserialize::<(u32, String)>() else { return };
                // It goes on to the window system, so it has to look like one.
                if let Some(token) = token_of(&token).filter(|_| self.id_of(number).is_some()) {
                    self.tokens.insert(number, token);
                }
            }
            Some("ActionInvoked") => {
                let Ok((number, action)) = body.deserialize::<(u32, String)>() else { return };
                if let Some(id) = self.id_of(number).filter(|_| action == DEFAULT) {
                    click(clicked, id, self.tokens.remove(&number));
                }
            }
            Some("NotificationClosed") => {
                let Ok((number, _)) = body.deserialize::<(u32, u32)>() else { return };
                self.tokens.remove(&number);
                self.numbers.retain(|(_, one)| *one != number);
            }
            _ => {}
        }
    }
}

/// The portal keeps our own ids, also when it starts again.
#[derive(Debug)]
struct Portal {
    proxy: Proxy<'static>,
    _listener: Task,
}

impl Portal {
    async fn open(bus: &Connection, clicked: mpsc::Sender<Click>) -> zbus::Result<Self> {
        let proxy: Proxy<'static> = portal::part(bus, PORTAL).await?;
        let mut invoked = proxy.receive_signal("ActionInvoked").await?;
        let listener = tokio::spawn(async move {
            while let Some(signal) = invoked.next().await {
                let body = signal.body();
                let Ok((id, action, more)) = body.deserialize::<(String, String, Vec<OwnedVariant>)>() else { continue };
                if action == OPEN {
                    click(&clicked, id, token_in(&more));
                }
            }
        });
        Ok(Self { proxy, _listener: Task(listener) })
    }

    async fn show(&self, notice: &Notice) -> zbus::Result<()> {
        let what = HashMap::from([
            ("title", Variant::from(notice.title.as_str())),
            ("body", Variant::from(notice.text.as_str())),
            ("default-action", Variant::from(OPEN)),
        ]);
        self.proxy.call_method("AddNotification", &(notice.id.as_str(), what)).await.map(drop)
    }

    async fn withdraw(&self, id: &str) -> zbus::Result<()> {
        self.proxy.call_method("RemoveNotification", &(id,)).await.map(drop)
    }
}

fn token_of(text: &str) -> Option<String> {
    crate::single::token(Some(text))
}

/// The token in what the portal knows of the click, which newer ones put behind the action's own value.
fn token_in(more: &[OwnedVariant]) -> Option<String> {
    more.iter().find_map(|one| {
        let Variant::Dict(entries) = &**one else { return None };
        let (_, token) = entries.iter().find(|(name, _)| matches!(name, Variant::Str(name) if name.as_str() == "activation-token"))?;
        match token {
            Variant::Str(token) => token_of(token.as_str()),
            Variant::Variant(token) => String::try_from(&**token).ok().and_then(|token| token_of(&token)),
            _ => None,
        }
    })
}

#[cfg(test)]
#[path = "linux_tests.rs"]
mod tests;
