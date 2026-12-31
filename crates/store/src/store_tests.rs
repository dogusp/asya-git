//! The store as a whole: its thread, and real files.

use std::{
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::Path,
    sync::Arc,
    time::Duration,
};

use crate::{Document, Draft, Held, Notice, Opened, Store, Theme, Trouble, Unsaved, disk::Disk, test_disk::TestDisk, tray::Pace};

const FAST: Pace = Pace {
    quiet: Duration::from_millis(5),
    most: Duration::from_millis(50),
    again: Duration::from_millis(5),
    again_most: Duration::from_millis(10),
    held: Duration::from_millis(5),
};
/// Nothing is written unless somebody asks for it.
const NEVER: Pace = Pace {
    quiet: Duration::from_secs(3_600),
    most: Duration::from_secs(3_600),
    again: Duration::from_secs(3_600),
    again_most: Duration::from_secs(3_600),
    held: Duration::from_secs(3_600),
};

fn open(disk: &Arc<TestDisk>, pace: Pace) -> Store {
    let disk: Arc<dyn Disk> = Arc::<TestDisk>::clone(disk);
    Store::open_on(disk, Path::new("/c"), Path::new("/s"), pace).unwrap().store
}

#[tokio::test]
async fn both_files_come_back() {
    let folder = tempfile::tempdir().unwrap();
    let (config, state) = (folder.path().join("a/config"), folder.path().join("a/state"));
    let Opened { store, notices } = Store::open(&config, &state).unwrap();
    assert!(notices.is_empty());
    store.change_settings(|settings| settings.appearance.theme = Theme::Dark);
    let id = store.change_state(|state| {
        let id = state.add_repository(Path::new("/home/mara/Git/harbour"));
        state.repository_mut(id).unwrap().keep_draft(Path::new("/home/mara/Git/harbour"), Draft::new("Longer bow", "", vec![]));
        id
    });
    assert_eq!(store.settings().appearance.theme, Theme::Dark, "it counts at once");
    store.settle().await.unwrap();
    drop(store);
    let Opened { store, notices } = Store::open(&config, &state).unwrap();
    assert!(notices.is_empty(), "{notices:?}");
    assert_eq!(store.settings().appearance.theme, Theme::Dark);
    let state = store.state();
    assert_eq!(state.repository(id).unwrap().draft(Path::new("/home/mara/Git/harbour")).unwrap().summary, "Longer bow");
}

#[tokio::test]
async fn many_changes_are_one_write() {
    let disk = Arc::new(TestDisk::default());
    let store = open(&disk, NEVER);
    for width in 0..100 {
        store.change_state(|state| state.window.width = width);
    }
    store.settle().await.unwrap();
    store.settle().await.unwrap();
    assert_eq!(disk.times_replaced("/s/state.json"), 1);
    assert_eq!(disk.times_replaced("/c/settings.json"), 0, "nobody changed the settings");
}

#[tokio::test]
async fn a_change_is_written_on_its_own() {
    let disk = Arc::new(TestDisk::default());
    let store = open(&disk, FAST);
    store.change_settings(|settings| settings.diffs.side_by_side = true);
    tokio::time::timeout(Duration::from_secs(20), async {
        while disk.get("/c/settings.json").is_none() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .unwrap();
}

#[test]
fn the_end_writes_what_is_left() {
    let disk = Arc::new(TestDisk::default());
    let store = open(&disk, NEVER);
    store.change_settings(|settings| settings.appearance.theme = Theme::Light);
    drop(store);
    assert_eq!(open(&disk, NEVER).settings().appearance.theme, Theme::Light);
}

#[tokio::test]
async fn trouble_is_told_and_taken_back() {
    let disk = Arc::new(TestDisk::default());
    let store = open(&disk, FAST);
    let mut unsaved = store.unsaved();
    disk.refuse(Some(io::ErrorKind::StorageFull));
    store.change_state(|state| state.panes.sidebar = 300);
    let limit = Duration::from_secs(20);
    tokio::time::timeout(limit, unsaved.wait_for(|unsaved| unsaved.state == Some(Trouble::DiskFull))).await.unwrap().unwrap();
    let left = store.settle().await.unwrap_err();
    assert_eq!((left.settings, left.state), (None, Some(Trouble::DiskFull)));
    assert_eq!(store.state().panes.sidebar, 300, "the value stays");
    disk.refuse(None);
    tokio::time::timeout(limit, unsaved.wait_for(Unsaved::is_nothing)).await.unwrap().unwrap();
    store.settle().await.unwrap();
    drop(store);
    assert_eq!(open(&disk, NEVER).state().panes.sidebar, 300);
}

#[tokio::test]
async fn a_second_store_writes_nothing() {
    let folder = tempfile::tempdir().unwrap();
    let first = Store::open(folder.path(), folder.path()).unwrap().store;
    first.change_settings(|settings| settings.appearance.theme = Theme::Dark);
    first.settle().await.unwrap();
    let Opened { store: second, notices } = Store::open(folder.path(), folder.path()).unwrap();
    assert_eq!(notices, [Notice::InUse(Document::Settings), Notice::InUse(Document::State)]);
    second.settle().await.unwrap();
    second.change_settings(|settings| settings.appearance.theme = Theme::Light);
    assert_eq!(second.settle().await.unwrap_err().settings, Some(Trouble::Held(Held::InUse)));
    drop(second);
    drop(first);
    let Opened { store, notices } = Store::open(folder.path(), folder.path()).unwrap();
    assert!(notices.is_empty());
    assert_eq!(store.settings().appearance.theme, Theme::Dark);
}

#[tokio::test]
async fn a_second_store_writes_once_the_first_is_gone() {
    let disk = Arc::new(TestDisk::default());
    let first = open(&disk, NEVER);
    let second = open(&disk, FAST);
    let mut unsaved = second.unsaved();
    second.change_state(|state| state.panes.sidebar = 300);
    let limit = Duration::from_secs(20);
    let is_held = |unsaved: &Unsaved| unsaved.state == Some(Trouble::Held(Held::InUse));
    tokio::time::timeout(limit, unsaved.wait_for(is_held)).await.unwrap().unwrap();
    drop(first);
    tokio::time::timeout(limit, unsaved.wait_for(Unsaved::is_nothing)).await.unwrap().unwrap();
    drop(second);
    assert_eq!(open(&disk, NEVER).state().panes.sidebar, 300);
}

#[tokio::test]
async fn a_second_store_takes_over_what_the_first_wrote() {
    let disk = Arc::new(TestDisk::default());
    let first = open(&disk, NEVER);
    let second = open(&disk, NEVER);
    first.change_settings(|settings| settings.appearance.theme = Theme::Dark);
    first.change_state(|state| state.panes.sidebar = 300);
    drop(first);
    second.change_state(|state| state.panes.branch = 400);
    let left = second.settle().await.unwrap_err();
    assert_eq!(second.settings().appearance.theme, Theme::Dark, "nobody changed the settings here");
    assert_eq!((left.settings, left.state), (None, Some(Trouble::Held(Held::InUse))), "but the state");
    drop(second);
    assert_eq!(open(&disk, NEVER).state().panes.sidebar, 300);
}

#[tokio::test]
async fn what_is_only_noted_keeps_no_file_away() {
    let disk = Arc::new(TestDisk::default());
    let first = open(&disk, NEVER);
    let second = open(&disk, NEVER);
    assert!(second.is_held() && !first.is_held());
    first.change_state(|state| state.panes.sidebar = 300);
    second.note_state(|state| state.window.width = 1_234);
    assert_eq!(second.state().window.width, 1_234, "it counts at once");
    second.settle().await.unwrap();
    assert!(second.unsaved().borrow().is_nothing(), "nobody hears of it");
    drop(first);
    second.settle().await.unwrap();
    assert!(!second.is_held());
    assert_eq!(second.state().panes.sidebar, 300, "what the other one wrote is here");
    second.note_state(|state| state.window.width = 1_111);
    second.settle().await.unwrap();
    drop(second);
    let state = open(&disk, NEVER).state();
    assert_eq!((state.panes.sidebar, state.window.width), (300, 1_111));
}

#[tokio::test]
async fn what_was_noted_is_written_when_nothing_else_came() {
    let disk = Arc::new(TestDisk::default());
    let first = open(&disk, NEVER);
    let second = open(&disk, NEVER);
    second.note_state(|state| state.window.width = 1_234);
    drop(first);
    // The first look finds the file free; what was noted has its time after it.
    second.settle().await.unwrap();
    second.settle().await.unwrap();
    drop(second);
    assert_eq!(open(&disk, NEVER).state().window.width, 1_234);
}

#[tokio::test]
async fn nobody_waits_for_a_writer_that_is_gone() {
    let disk = Arc::new(TestDisk::default());
    let store = open(&disk, NEVER);
    disk.panic_at_the_next_write();
    store.change_settings(|settings| settings.appearance.theme = Theme::Dark);
    for _ in 0..2 {
        let left = tokio::time::timeout(Duration::from_secs(20), store.settle()).await.unwrap().unwrap_err();
        assert!(left.settings.is_some() && left.state.is_some());
    }
    assert!(!store.unsaved().borrow().is_nothing());
    assert_eq!(store.settings().appearance.theme, Theme::Dark);
}

#[cfg(unix)]
#[tokio::test]
async fn a_real_link_that_leads_nowhere_stays() {
    let folder = tempfile::tempdir().unwrap();
    let (link, target) = (folder.path().join("settings.json"), folder.path().join("drive/mine.json"));
    std::os::unix::fs::symlink(&target, &link).unwrap();
    let Opened { store, notices } = Store::open(folder.path(), folder.path()).unwrap();
    assert!(matches!(&notices[..], [Notice::Unreadable(Document::Settings, _)]), "{notices:?}");
    store.change_settings(|settings| settings.appearance.theme = Theme::Dark);
    assert_eq!(store.settle().await.unwrap_err().settings, Some(Trouble::Held(Held::Unreadable)));
    assert_eq!(std::fs::read_link(&link).unwrap(), target);
}

#[tokio::test]
async fn a_change_that_panics_changes_nothing() {
    let disk = Arc::new(TestDisk::default());
    let store = open(&disk, NEVER);
    let panicked = catch_unwind(AssertUnwindSafe(|| {
        store.change_settings(|settings| {
            settings.appearance.theme = Theme::Dark;
            panic!("on purpose");
        });
    }));
    assert!(panicked.is_err());
    assert_eq!(store.settings().appearance.theme, Theme::System);
    store.change_settings(|settings| settings.appearance.theme = Theme::Light);
    store.settle().await.unwrap();
}

#[cfg(unix)]
#[tokio::test]
async fn only_the_user_reads_the_files_and_links_stay() {
    use std::{fs, os::unix::fs::PermissionsExt as _};

    let folder = tempfile::tempdir().unwrap();
    let (config, elsewhere) = (folder.path().join("config"), folder.path().join("elsewhere"));
    fs::create_dir(&config).unwrap();
    fs::create_dir(&elsewhere).unwrap();
    fs::write(elsewhere.join("mine.json"), r#"{ "version": 1 }"#).unwrap();
    std::os::unix::fs::symlink(elsewhere.join("mine.json"), config.join("settings.json")).unwrap();
    let store = Store::open(&config, &config).unwrap().store;
    store.change_settings(|settings| settings.appearance.theme = Theme::Dark);
    store.change_state(|state| state.window.width = 1);
    store.settle().await.unwrap();
    assert!(fs::symlink_metadata(config.join("settings.json")).unwrap().is_symlink());
    assert!(fs::read_to_string(elsewhere.join("mine.json")).unwrap().contains("dark"));
    for file in [elsewhere.join("mine.json"), config.join("state.json")] {
        assert_eq!(fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
    }
}
