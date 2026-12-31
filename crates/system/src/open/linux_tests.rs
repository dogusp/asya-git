use zbus::interface;

use super::*;
use crate::linux::test_bus::{FakePortal, TestBus};

fn text(options: &std::collections::HashMap<String, zbus::OwnedVariant>, name: &str) -> Option<String> {
    Some(options.get(name)?.try_clone().unwrap().try_into().unwrap())
}

#[tokio::test]
async fn the_portal_gets_the_link_and_the_token() {
    let bus = TestBus::start().await;
    let us = bus.connect().await;
    let portal = FakePortal::on(&bus).await;
    let address = Url::parse("https://example.org/a?b").unwrap();
    link_on(&us, &address, Some("token 1")).await.unwrap();
    link_on(&us, &address, None).await.unwrap();
    let calls = portal.calls();
    assert_eq!((calls[0].method, calls[0].what.as_str()), ("OpenURI", "https://example.org/a?b"));
    assert_eq!(text(&calls[0].options, "activation_token").as_deref(), Some("token 1"));
    assert_eq!(text(&calls[1].options, "activation_token"), None);
}

#[tokio::test]
async fn the_portal_gets_files_as_open_ones() {
    let bus = TestBus::start().await;
    let us = bus.connect().await;
    let portal = FakePortal::on(&bus).await;
    let folder = tempfile::tempdir().unwrap();
    let file = folder.path().canonicalize().unwrap().join("a b.txt");
    std::fs::write(&file, "").unwrap();
    for method in ["OpenFile", "OpenDirectory"] {
        file_on(&us, method, &file, None).await.unwrap();
        let calls = portal.calls();
        assert_eq!((calls[0].method, calls[0].what.as_str()), (method, file.to_str().unwrap()));
    }
}

#[tokio::test]
async fn a_link_is_shown_where_it_is_itself() {
    let bus = TestBus::start().await;
    let us = bus.connect().await;
    let portal = FakePortal::on(&bus).await;
    let folder = tempfile::tempdir().unwrap();
    let [here, elsewhere] = ["here", "elsewhere"].map(|name| folder.path().canonicalize().unwrap().join(name));
    for one in [&here, &elsewhere] {
        std::fs::create_dir(one).unwrap();
    }
    std::fs::write(elsewhere.join("a"), "").unwrap();
    for (name, leads_to) in [("link", elsewhere.join("a")), ("broken", "none".into())] {
        std::os::unix::fs::symlink(leads_to, here.join(name)).unwrap();
        show_on(&us, &here.join(name), None).await.unwrap();
        let calls = portal.calls();
        assert_eq!((calls[0].method, calls[0].what.as_str()), ("OpenFile", here.to_str().unwrap()));
    }
    show_on(&us, &elsewhere.join("a"), None).await.unwrap();
    assert_eq!(portal.calls()[0].method, "OpenDirectory");
}

#[tokio::test]
async fn no_a_failure_and_no_portal_are_three_answers() {
    let bus = TestBus::start().await;
    let us = bus.connect().await;
    let address = Url::parse("https://example.org").unwrap();
    assert!(matches!(link_on(&us, &address, None).await, Err(Refusal::Absent)));
    let portal = FakePortal::on(&bus).await;
    portal.answer(1);
    assert!(matches!(link_on(&us, &address, None).await, Err(Refusal::Dismissed)));
    portal.answer(2);
    assert!(matches!(link_on(&us, &address, None).await, Err(Refusal::Failed(_))));
}

struct Manager(std::sync::Mutex<Option<(Vec<String>, String)>>);

#[interface(name = "org.freedesktop.FileManager1")]
impl Manager {
    #[zbus(name = "ShowItems")]
    fn show_items(&self, addresses: Vec<String>, token: String) {
        *self.0.lock().unwrap() = Some((addresses, token));
    }
}

#[tokio::test]
async fn a_file_manager_gets_the_address_of_the_file() {
    let bus = TestBus::start().await;
    let us = bus.connect().await;
    let path = Path::new("/a b/c%");
    assert!(matches!(manager_on(&us, "ShowItems", path, None).await, Err(Refusal::Absent)));
    let manager = zbus::connection::Builder::address(bus.address.as_str())
        .serve_at("/org/freedesktop/FileManager1", Manager(std::sync::Mutex::default()))
        .name("org.freedesktop.FileManager1")
        .build()
        .await
        .unwrap();
    manager_on(&us, "ShowItems", path, Some("t")).await.unwrap();
    let served = manager.object_server().interface::<_, Manager>("/org/freedesktop/FileManager1").await.unwrap();
    let got = served.get().await.0.lock().unwrap().take();
    assert_eq!(got, Some((vec!["file:///a%20b/c%25".to_owned()], "t".to_owned())));
}
