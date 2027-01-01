#![allow(
    clippy::used_underscore_binding,
    clippy::needless_pass_by_value,
    clippy::unused_async,
    clippy::unused_async_trait_impl,
    reason = "the interfaces of the desktop say what these functions take"
)]
use std::{sync::Mutex as Lock, time::Duration};

use zbus::interface;

use super::*;
use crate::{linux::test_bus::TestBus, notify::Clicks};

type Hints = HashMap<String, OwnedVariant>;

#[derive(Debug, PartialEq, Eq)]
enum Asked {
    Notify { replaces: u32, title: String, text: String },
    Close(u32),
}

/// A stand-in for the desktop's server. Its numbers begin at 7.
struct FakeServer {
    asked: Arc<Lock<Vec<Asked>>>,
    last: Lock<u32>,
    can: Vec<String>,
}

#[interface(name = "org.freedesktop.Notifications")]
impl FakeServer {
    fn get_capabilities(&self) -> Vec<String> {
        self.can.clone()
    }

    #[allow(clippy::too_many_arguments, reason = "the standard's own")]
    fn notify(
        &self,
        _name: String,
        replaces: u32,
        _icon: String,
        title: String,
        text: String,
        actions: Vec<String>,
        hints: Hints,
        _time: i32,
    ) -> u32 {
        assert_eq!(actions[0], DEFAULT);
        assert!(hints.contains_key("desktop-entry"));
        self.asked.lock().unwrap().push(Asked::Notify { replaces, title, text });
        if replaces != 0 {
            return replaces;
        }
        let mut last = self.last.lock().unwrap();
        *last += 1;
        *last
    }

    fn close_notification(&self, number: u32) {
        self.asked.lock().unwrap().push(Asked::Close(number));
    }
}

struct Stage {
    bus: TestBus,
    server: Connection,
    asked: Arc<Lock<Vec<Asked>>>,
}

impl Stage {
    async fn new(can: &[&str]) -> Self {
        let bus = TestBus::start().await;
        let asked = Arc::default();
        let server = Self::server(&bus, &asked, can).await;
        Self { bus, server, asked }
    }

    async fn server(bus: &TestBus, asked: &Arc<Lock<Vec<Asked>>>, can: &[&str]) -> Connection {
        let fake = FakeServer { asked: Arc::clone(asked), last: Lock::new(6), can: can.iter().map(|one| (*one).to_owned()).collect() };
        let builder = zbus::connection::Builder::address(bus.address.as_str());
        builder.serve_at(PATH, fake).name(NAME).build().await.unwrap()
    }

    async fn ours(&self) -> (Server, Clicks) {
        let (clicked, clicks) = mpsc::channel(4);
        (Server::open(&self.bus.connect().await, clicked).await.unwrap(), Clicks(clicks))
    }

    async fn say(&self, signal: &str, number: u32, word: &str) {
        self.server.emit_signal(None::<&str>, PATH, NAME, signal, &(number, word)).await.unwrap();
    }

    fn asked(&self) -> Vec<Asked> {
        std::mem::take(&mut *self.asked.lock().unwrap())
    }
}

fn notice(id: &str, text: &str) -> Notice {
    Notice::new(id, "Title", text).unwrap()
}

#[tokio::test]
async fn a_click_comes_back_with_its_id_and_token() {
    let stage = Stage::new(&[]).await;
    let (ours, mut clicks) = stage.ours().await;
    ours.show(&notice("one", "a")).await.unwrap();
    ours.show(&notice("two", "b")).await.unwrap();
    // Of others, or another action.
    stage.say("ActionInvoked", 99, DEFAULT).await;
    stage.say("ActionInvoked", 7, "settings").await;
    stage.say("ActivationToken", 8, "token").await;
    stage.say("ActionInvoked", 8, DEFAULT).await;
    stage.say("ActionInvoked", 7, DEFAULT).await;
    assert_eq!(clicks.next().await, Some(Click { id: "two".to_owned(), activation: Some("token".to_owned()) }));
    assert_eq!(clicks.next().await, Some(Click { id: "one".to_owned(), activation: None }));
}

#[tokio::test]
async fn the_same_id_replaces_and_can_be_withdrawn() {
    let stage = Stage::new(&["body-markup"]).await;
    let (ours, _clicks) = stage.ours().await;
    ours.show(&notice("one", "<b>")).await.unwrap();
    ours.show(&notice("one", "&")).await.unwrap();
    ours.withdraw("one").await.unwrap();
    ours.withdraw("one").await.unwrap();
    ours.withdraw("other").await.unwrap();
    let title = || "Title".to_owned();
    assert_eq!(
        stage.asked(),
        [
            Asked::Notify { replaces: 0, title: title(), text: "&lt;b&gt;".to_owned() },
            Asked::Notify { replaces: 7, title: title(), text: "&amp;".to_owned() },
            Asked::Close(7),
        ]
    );
}

#[tokio::test]
async fn a_server_without_markup_gets_the_text_as_it_is() {
    let stage = Stage::new(&["body"]).await;
    let (ours, _clicks) = stage.ours().await;
    ours.show(&notice("one", "a < b")).await.unwrap();
    assert_eq!(stage.asked(), [Asked::Notify { replaces: 0, title: "Title".to_owned(), text: "a < b".to_owned() }]);
}

#[tokio::test]
async fn numbers_of_a_server_that_ended_are_forgotten() {
    let mut stage = Stage::new(&[]).await;
    let (ours, _clicks) = stage.ours().await;
    ours.show(&notice("one", "a")).await.unwrap();
    let _ = stage.asked();
    let old = std::mem::replace(&mut stage.server, stage.bus.connect().await);
    old.close().await.unwrap();
    // The news of its end comes by itself.
    for _ in 0..100 {
        if ours.shown.lock().await.numbers.is_empty() {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    let missing = ours.show(&notice("one", "b")).await.unwrap_err();
    assert!(is_absent(&missing), "{missing}");
    stage.server = Stage::server(&stage.bus, &stage.asked, &[]).await;
    ours.show(&notice("one", "c")).await.unwrap();
    assert_eq!(stage.asked(), [Asked::Notify { replaces: 0, title: "Title".to_owned(), text: "c".to_owned() }]);
}

#[tokio::test]
async fn what_can_be_no_token_is_left_out_of_the_click() {
    let stage = Stage::new(&[]).await;
    let (ours, mut clicks) = stage.ours().await;
    ours.show(&notice("one", "a")).await.unwrap();
    for bad in ["", "a\nb", "x".repeat(10_000).as_str()] {
        stage.say("ActivationToken", 7, bad).await;
        stage.say("ActionInvoked", 7, DEFAULT).await;
        assert_eq!(clicks.next().await, Some(Click { id: "one".to_owned(), activation: None }));
    }
    let platform = HashMap::from([("activation-token", Variant::from("a\u{1b}b"))]);
    let more = [OwnedVariant::try_from(Variant::from(platform)).unwrap()];
    assert_eq!(token_in(&more), None);
}

/// A stand-in for the portal's part.
struct FakePortal(Arc<Lock<Vec<String>>>);

#[interface(name = "org.freedesktop.portal.Notification")]
impl FakePortal {
    fn add_notification(&self, id: String, what: Hints) {
        let text = |name: &str| String::try_from(&*what[name]).unwrap();
        self.0.lock().unwrap().push(format!("{id}: {} | {} | {}", text("title"), text("body"), text("default-action")));
    }

    fn remove_notification(&self, id: String) {
        self.0.lock().unwrap().push(format!("-{id}"));
    }
}

#[tokio::test]
async fn the_portal_keeps_our_own_ids() {
    let bus = TestBus::start().await;
    let asked = Arc::new(Lock::new(Vec::new()));
    let builder = zbus::connection::Builder::address(bus.address.as_str());
    let builder = builder.serve_at(portal::PATH, FakePortal(Arc::clone(&asked))).name(portal::NAME);
    let server = builder.build().await.unwrap();
    let (clicked, clicks) = mpsc::channel(4);
    let mut clicks = Clicks(clicks);
    let ours = Portal::open(&bus.connect().await, clicked).await.unwrap();
    ours.show(&notice("one", "a & b")).await.unwrap();
    ours.withdraw("one").await.unwrap();
    assert_eq!(*asked.lock().unwrap(), ["one: Title | a & b | open", "-one"]);
    let platform = HashMap::from([("activation-token", Variant::from("t"))]);
    for (action, more) in [("app.other", vec![]), (OPEN, vec![]), (OPEN, vec![Variant::from(platform)])] {
        server.emit_signal(None::<&str>, portal::PATH, PORTAL, "ActionInvoked", &("one", action, more)).await.unwrap();
    }
    assert_eq!(clicks.next().await, Some(Click { id: "one".to_owned(), activation: None }));
    assert_eq!(clicks.next().await, Some(Click { id: "one".to_owned(), activation: Some("t".to_owned()) }));
}
