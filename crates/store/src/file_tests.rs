use proptest::prelude::*;
use serde::Deserialize;
use serde_json::json;

use super::*;
use crate::{
    settings::{Settings, Theme},
    state::State,
    test_disk::TestDisk,
};

const FILE: &str = "/c/settings.json";
const COPY: &str = "/c/settings.json.bak";

fn open(disk: &Arc<TestDisk>) -> Found<Settings> {
    let disk: Arc<dyn Disk> = Arc::<TestDisk>::clone(disk);
    PaperFile::open(disk, Path::new("/c"))
}

fn with(theme: Theme) -> Settings {
    let mut settings = Settings::default();
    settings.appearance.theme = theme;
    settings
}

fn bytes(theme: Theme) -> Vec<u8> {
    render(&with(theme)).unwrap()
}

/// Light in the copy, dark in the file.
fn twice_written() -> TestDisk {
    let disk = TestDisk::default();
    disk.put(COPY, &bytes(Theme::Light));
    disk.put(FILE, &bytes(Theme::Dark));
    disk
}

/// What a start on this disk finds, and whether it had something to tell.
fn theme_on(disk: TestDisk) -> (Theme, Vec<Notice>) {
    let found = open(&Arc::new(disk));
    (found.paper.appearance.theme, found.notices)
}

#[test]
fn the_first_start_finds_nothing_and_says_nothing() {
    let disk = Arc::new(TestDisk::default());
    let mut found = open(&disk);
    assert_eq!((&found.paper, found.notices.len(), found.file.is_due()), (&Settings::default(), 0, false));
    found.file.write(&with(Theme::Dark)).unwrap();
    assert_eq!(disk.names(), [FILE]);
    assert_eq!(theme_on(disk.as_it_is()), (Theme::Dark, vec![]));
}

#[test]
fn the_copy_is_one_write_behind() {
    let disk = Arc::new(TestDisk::default());
    let mut file = open(&disk).file;
    for theme in [Theme::Light, Theme::Dark, Theme::System] {
        file.write(&with(theme)).unwrap();
    }
    assert_eq!((disk.get(FILE), disk.get(COPY)), (Some(bytes(Theme::System)), Some(bytes(Theme::Dark))));
    file.write(&with(Theme::System)).unwrap();
    assert_eq!(disk.get(COPY), Some(bytes(Theme::Dark)), "the same again is no write");
}

#[test]
fn a_write_cut_off_at_any_step_leaves_the_old_or_the_new() {
    for steps in 0.. {
        let disk = Arc::new(twice_written());
        let mut file = open(&disk).file;
        disk.cut_after(steps);
        let result = file.write(&with(Theme::System));
        let left = std::iter::once(disk.as_it_is()).chain(disk.after_power_loss());
        for (count, disk) in left.enumerate() {
            let (theme, notices) = theme_on(disk);
            assert!(notices.is_empty(), "after {steps} steps, {count}: {notices:?}");
            assert!(theme == Theme::System || (result.is_err() && theme == Theme::Dark), "after {steps} steps, {count}: {theme:?}");
        }
        if result.is_ok() {
            assert!(steps > 5, "every step was cut off once");
            return;
        }
    }
}

#[test]
fn the_first_write_cut_off_leaves_nothing_or_all() {
    for steps in 0.. {
        let disk = Arc::new(TestDisk::default());
        let mut file = open(&disk).file;
        disk.cut_after(steps);
        let result = file.write(&with(Theme::Dark));
        for disk in std::iter::once(disk.as_it_is()).chain(disk.after_power_loss()) {
            let (theme, notices) = theme_on(disk);
            assert!(notices.is_empty(), "{notices:?}");
            assert!(theme == Theme::Dark || (result.is_err() && theme == Theme::System));
        }
        if result.is_ok() {
            return;
        }
    }
}

#[test]
fn mending_a_damaged_file_can_be_cut_off_too() {
    for steps in 0.. {
        let disk = Arc::new(twice_written());
        disk.put(FILE, b"{ \"version\": 1, \"appea");
        disk.cut_after(steps);
        let mut found = open(&disk);
        assert_eq!(found.paper.appearance.theme, Theme::Light);
        let result = found.file.write(&with(Theme::Dark));
        for disk in std::iter::once(disk.as_it_is()).chain(disk.after_power_loss()) {
            assert!(disk.holds(b"{ \"version\": 1, \"appea"), "the damaged file is never lost");
            let (theme, _) = theme_on(disk);
            assert!(theme == Theme::Dark || (result.is_err() && theme == Theme::Light), "after {steps} steps: {theme:?}");
        }
        if result.is_ok() {
            return;
        }
    }
}

#[test]
fn after_a_cut_the_next_write_works() {
    for steps in 0..12 {
        let disk = Arc::new(twice_written());
        let mut file = open(&disk).file;
        disk.cut_after(steps);
        let _ = file.write(&with(Theme::System));
        disk.cut_after(usize::MAX);
        file.write(&with(Theme::Light)).unwrap();
        assert_eq!(theme_on(disk.as_it_is()), (Theme::Light, vec![]));
        assert_eq!(disk.names(), [FILE, COPY], "nothing is left lying");
    }
}

#[test]
fn a_full_disk_is_told_and_costs_nothing() {
    let disk = Arc::new(twice_written());
    let mut file = open(&disk).file;
    for room in [0, 10] {
        disk.set_room(Some(room));
        assert_eq!(file.write(&with(Theme::System)), Err(Trouble::DiskFull));
        assert_eq!(disk.names(), [FILE, COPY], "half a file takes no room");
        assert_eq!(theme_on(disk.as_it_is()), (Theme::Dark, vec![]));
    }
    disk.set_room(None);
    file.write(&with(Theme::System)).unwrap();
    assert_eq!(theme_on(disk.as_it_is()), (Theme::System, vec![]));
}

#[test]
fn a_folder_that_cant_be_written_to_is_told() {
    let disk = Arc::new(twice_written());
    let mut file = open(&disk).file;
    for refusal in [io::ErrorKind::PermissionDenied, io::ErrorKind::ReadOnlyFilesystem] {
        disk.refuse(Some(refusal));
        assert_eq!(file.write(&with(Theme::System)), Err(Trouble::ReadOnly));
    }
}

#[test]
fn a_damaged_file_is_kept_and_the_copy_used() {
    let disk = Arc::new(twice_written());
    disk.put(FILE, b"\0\0\0\0");
    let mut found = open(&disk);
    assert_eq!(found.paper, with(Theme::Light));
    let [Notice::Damaged { document: Document::Settings, kept: Some(kept), kept_copy: None, used: Used::Copy }] = &found.notices[..] else {
        panic!("{:?}", found.notices)
    };
    assert_eq!(disk.get(kept.to_str().unwrap()).unwrap(), b"\0\0\0\0");
    assert!(found.file.is_due(), "the good content goes back to its place");
    found.file.write(&found.paper).unwrap();
    assert_eq!(theme_on(disk.as_it_is()), (Theme::Light, vec![]));
}

#[test]
fn with_both_damaged_it_starts_anew_and_keeps_both() {
    let disk = Arc::new(twice_written());
    disk.put(FILE, b"[1]");
    disk.put(COPY, b"{}");
    let found = open(&disk);
    assert_eq!(found.paper, Settings::default());
    let both = matches!(&found.notices[..], [Notice::Damaged { kept: Some(_), kept_copy: Some(_), used: Used::Defaults, .. }]);
    assert!(both, "{:?}", found.notices);
    assert!(disk.holds(b"[1]") && disk.holds(b"{}"));
    assert!(disk.get(FILE).is_none() && disk.get(COPY).is_none());
}

#[test]
fn two_damaged_files_of_one_second_are_both_kept() {
    let disk = Arc::new(TestDisk::default());
    for bytes in [&b"one"[..], b"two", b"three"] {
        disk.put(FILE, bytes);
        drop(open(&disk));
    }
    assert!(disk.holds(b"one") && disk.holds(b"two") && disk.holds(b"three"));
}

#[test]
fn a_damaged_file_that_cant_be_moved_is_not_written_over() {
    let disk = Arc::new(twice_written());
    disk.put(FILE, b"damaged");
    disk.refuse(Some(io::ErrorKind::PermissionDenied));
    let mut found = open(&disk);
    assert!(matches!(&found.notices[..], [Notice::Damaged { kept: None, used: Used::Copy, .. }]), "{:?}", found.notices);
    assert_eq!(found.file.write(&found.paper), Err(Trouble::ReadOnly));
    disk.refuse(None);
    found.file.write(&with(Theme::System)).unwrap();
    assert!(disk.holds(b"damaged"));
    assert_eq!(disk.get(FILE), Some(bytes(Theme::System)));
}

#[test]
fn a_file_that_is_gone_comes_back_from_its_copy() {
    let disk = Arc::new(TestDisk::default());
    disk.put(COPY, &bytes(Theme::Light));
    let found = open(&disk);
    assert_eq!((found.paper, &found.notices[..]), (with(Theme::Light), &[Notice::Missing(Document::Settings)][..]));
    assert!(found.file.is_due());

    let disk = Arc::new(TestDisk::default());
    disk.put(COPY, b"damaged");
    let found = open(&disk);
    assert!(matches!(&found.notices[..], [Notice::Damaged { kept: Some(_), used: Used::Defaults, .. }]), "{:?}", found.notices);
    assert!(disk.holds(b"damaged"));
}

#[test]
fn a_newer_file_is_used_and_never_written_over() {
    let newer = br#"{ "version": 2, "appearance": { "theme": "dark", "accent": { "hue": 7 } } }"#;
    for place in [FILE, COPY] {
        let disk = Arc::new(TestDisk::default());
        disk.put(place, newer);
        let mut found = open(&disk);
        assert_eq!(found.paper.appearance.theme, Theme::Dark, "what is understood is used");
        assert!(found.notices.contains(&Notice::Newer(Document::Settings)));
        assert!(!found.file.is_due());
        assert_eq!(found.file.write(&with(Theme::Light)), Err(Held::Newer.into()));
        assert_eq!((disk.names(), disk.get(place).unwrap()), (vec![place.to_owned()], newer.to_vec()));
    }
}

#[test]
fn a_file_that_cant_be_read_is_not_written_over() {
    let disk = Arc::new(twice_written());
    disk.make_unreadable(FILE);
    let mut found = open(&disk);
    assert_eq!(found.paper, with(Theme::Light));
    assert!(matches!(&found.notices[..], [Notice::Unreadable(Document::Settings, _)]));
    assert_eq!(found.file.write(&with(Theme::System)), Err(Held::Unreadable.into()));
    assert_eq!(disk.get(FILE), Some(bytes(Theme::Dark)));
}

#[test]
fn a_copy_that_cant_be_read_is_not_written_over() {
    // Without the file, and beside a damaged one.
    for file in [None, Some(b"damaged")] {
        let disk = Arc::new(TestDisk::default());
        disk.put(COPY, &bytes(Theme::Light));
        if let Some(bytes) = file {
            disk.put(FILE, bytes);
        }
        disk.make_unreadable(COPY);
        let mut found = open(&disk);
        let is_told = found.notices.iter().any(|notice| matches!(notice, Notice::Unreadable(Document::Settings, _)));
        assert!(is_told, "{:?}", found.notices);
        assert_eq!(found.paper, Settings::default());
        assert_eq!(found.file.write(&with(Theme::System)), Err(Held::Unreadable.into()));
        assert_eq!(disk.get(COPY), Some(bytes(Theme::Light)));
    }
}

#[test]
fn a_link_that_leads_nowhere_stays() {
    let disk = Arc::new(TestDisk::default());
    disk.set_loose_link(Some(FILE));
    let mut found = open(&disk);
    assert!(matches!(&found.notices[..], [Notice::Unreadable(Document::Settings, _)]), "{:?}", found.notices);
    assert_eq!(found.file.write(&with(Theme::Dark)), Err(Held::Unreadable.into()));
    assert!(disk.names().is_empty());
}

/// Tries again, with a memory that takes something else or not. Gives what it was offered.
fn try_again(file: &mut PaperFile, takes: bool) -> Option<Theme> {
    let mut offered = None;
    file.try_again(|paper: Settings| {
        offered = Some(paper.appearance.theme);
        takes
    });
    offered
}

#[test]
fn when_the_other_one_is_gone_this_one_writes() {
    let disk = Arc::new(twice_written());
    let first = open(&disk);
    let mut second = open(&disk).file;
    assert_eq!((try_again(&mut second, true), second.may_come_free()), (None, true), "it is still there");
    drop(first);
    assert_eq!((try_again(&mut second, false), second.may_come_free()), (None, false), "the file is what it was");
    second.write(&with(Theme::System)).unwrap();
    assert_eq!((disk.get(FILE), disk.get(COPY)), (Some(bytes(Theme::System)), Some(bytes(Theme::Dark))));
    assert!(matches!(&open(&disk).notices[..], [Notice::InUse(_)]), "now this one holds it");
}

#[test]
fn what_the_other_one_wrote_is_taken_or_left() {
    for takes in [false, true] {
        let disk = Arc::new(twice_written());
        let mut first = open(&disk).file;
        let mut second = open(&disk).file;
        first.write(&with(Theme::Light)).unwrap();
        drop(first);
        assert_eq!(try_again(&mut second, takes), Some(Theme::Light));
        assert_eq!(second.may_come_free(), !takes);
        assert_eq!(second.write(&with(Theme::System)).is_ok(), takes);
        assert_eq!(disk.get(FILE), Some(bytes(if takes { Theme::System } else { Theme::Light })));
        let third = open(&disk);
        assert_eq!(third.notices.is_empty(), !takes, "one that writes nothing holds nothing");
    }
}

#[test]
fn a_damaged_file_that_the_other_one_mended_is_not_moved() {
    let disk = Arc::new(twice_written());
    let mut first = open(&disk).file;
    disk.put(FILE, b"damaged");
    let mut second = open(&disk).file;
    first.write(&with(Theme::System)).unwrap();
    drop(first);
    assert_eq!(try_again(&mut second, true), Some(Theme::System));
    second.write(&with(Theme::Light)).unwrap();
    assert_eq!(disk.names(), [FILE, COPY], "nothing good is put aside as damaged");
}

#[test]
fn a_file_that_can_be_read_again_is_looked_at_first() {
    let disk = Arc::new(twice_written());
    disk.make_unreadable(FILE);
    let mut file = open(&disk).file;
    assert_eq!((try_again(&mut file, true), file.may_come_free()), (None, true));
    disk.make_readable();
    assert_eq!((try_again(&mut file, false), file.may_come_free()), (Some(Theme::Dark), true), "nobody saw it at the start");
    assert_eq!((try_again(&mut file, true), file.may_come_free()), (Some(Theme::Dark), false));
    file.write(&with(Theme::System)).unwrap();
    assert_eq!(disk.get(COPY), Some(bytes(Theme::Dark)));

    let disk = Arc::new(TestDisk::default());
    disk.set_loose_link(Some(FILE));
    let mut file = open(&disk).file;
    disk.set_loose_link(None);
    disk.put(FILE, b"damaged");
    assert_eq!((try_again(&mut file, true), file.may_come_free()), (None, true), "a damaged one is for the next start");
    assert_eq!(disk.names(), [FILE]);
}

#[test]
fn only_one_writes() {
    let disk = Arc::new(twice_written());
    let first = open(&disk);
    let mut second = open(&disk);
    assert_eq!((&second.paper, &second.notices[..]), (&with(Theme::Dark), &[Notice::InUse(Document::Settings)][..]));
    assert_eq!(second.file.write(&with(Theme::System)), Err(Held::InUse.into()));
    drop((first, second));
    let mut third = open(&disk);
    assert!(third.notices.is_empty());
    third.file.write(&with(Theme::System)).unwrap();
}

#[test]
fn the_second_one_moves_no_damaged_file() {
    let disk = Arc::new(twice_written());
    let first = open(&disk);
    disk.put(FILE, b"damaged");
    let second = open(&disk);
    assert_eq!(second.notices.len(), 2, "{:?}", second.notices);
    assert_eq!(disk.get(FILE).unwrap(), b"damaged");
    drop(first);
}

#[test]
fn values_nobody_knows_are_named() {
    let disk = Arc::new(TestDisk::default());
    disk.put(FILE, br#"{ "version": 1, "appearance": { "theme": "sepia" } }"#);
    let found = open(&disk);
    assert_eq!(found.notices, [Notice::NotUnderstood(Document::Settings, vec!["appearance.theme".to_owned()])]);
}

#[test]
fn a_mark_before_the_text_does_no_harm() {
    let disk = Arc::new(TestDisk::default());
    disk.put(FILE, &[&b"\xef\xbb\xbf"[..], &bytes(Theme::Dark)].concat());
    assert_eq!(theme_on(disk.as_it_is()), (Theme::Dark, vec![]));
}

/// A document that has been through a change of its form.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
struct Second {
    title: String,
}

impl Paper for Second {
    const DOCUMENT: Document = Document::Settings;
    const STEPS: &'static [Step] = &[|mut fields| {
        let name = fields.remove("name")?;
        fields.insert("title".to_owned(), name);
        Some(fields)
    }];

    fn read(fields: Fields) -> Option<(Self, Vec<String>)> {
        serde_json::from_value(Value::Object(fields)).ok().map(|paper| (paper, Vec::new()))
    }
}

#[test]
fn an_older_file_is_brought_up_and_kept() {
    let older = br#"{ "version": 1, "name": "Heron" }"#;
    let disk = Arc::new(TestDisk::default());
    disk.put(FILE, older);
    let shared: Arc<dyn Disk> = Arc::<TestDisk>::clone(&disk);
    let mut found: Found<Second> = PaperFile::open(shared, Path::new("/c"));
    assert_eq!((found.paper.title.as_str(), found.notices.len(), found.file.is_due()), ("Heron", 0, true));
    found.file.write(&found.paper).unwrap();
    let written: Value = serde_json::from_slice(&disk.get(FILE).unwrap()).unwrap();
    assert_eq!(written, json!({ "version": 2, "title": "Heron" }));
    assert_eq!((disk.get(COPY).unwrap(), disk.get("/c/settings.json.version-1").unwrap()), (older.to_vec(), older.to_vec()));
}

#[test]
fn an_older_file_of_no_known_form_is_damaged() {
    assert!(matches!(parse::<Second>(br#"{ "version": 1, "title": "Heron" }"#, Second::STEPS), Content::Damaged));
    assert!(matches!(parse::<Second>(br#"{ "version": 0, "name": "Heron" }"#, Second::STEPS), Content::Damaged));
    assert!(matches!(parse::<Second>(br#"{ "version": "2", "title": "Heron" }"#, Second::STEPS), Content::Damaged));
}

fn any_value() -> impl Strategy<Value = Value> {
    let leaf = prop_oneof![
        Just(Value::Null),
        any::<bool>().prop_map(Value::from),
        any::<i64>().prop_map(Value::from),
        any::<u64>().prop_map(Value::from),
        proptest::num::f64::NORMAL.prop_map(Value::from),
        ".{0,12}".prop_map(Value::from),
    ];
    leaf.prop_recursive(4, 32, 6, |inner| {
        prop_oneof![
            proptest::collection::vec(inner.clone(), 0..6).prop_map(Value::from),
            proptest::collection::btree_map("[a-z]{1,6}", inner, 0..6).prop_map(|fields| Value::Object(fields.into_iter().collect())),
        ]
    })
}

proptest! {
    #[test]
    fn unknown_fields_survive_a_round(value in any_value(), inner in any_value()) {
        // Names no version has: a hyphen is in none of ours.
        let fields = json!({ "version": 1, "x-one": value, "diffs": { "x-two": inner }, "window": { "x-three": inner } });
        let bytes = serde_json::to_vec(&fields).unwrap();
        let Content::Good { paper, .. } = parse::<Settings>(&bytes, &[]) else { panic!("not read") };
        let written: Value = serde_json::from_slice(&render(&paper).unwrap()).unwrap();
        prop_assert_eq!((&written["x-one"], &written["diffs"]["x-two"]), (&fields["x-one"], &inner));
        let Content::Good { paper, .. } = parse::<State>(&bytes, &[]) else { panic!("not read") };
        let written: Value = serde_json::from_slice(&render(&paper).unwrap()).unwrap();
        prop_assert_eq!((&written["x-one"], &written["window"]["x-three"]), (&fields["x-one"], &inner));
    }

    #[test]
    fn damage_at_any_place_is_found_or_does_no_harm(place in any::<prop::sample::Index>(), length in 1_usize..64, with in any::<u8>()) {
        let disk = Arc::new(twice_written());
        let mut damaged = bytes(Theme::Dark);
        let from = place.index(damaged.len());
        let to = damaged.len().min(from + length);
        damaged[from..to].fill(with);
        disk.put(FILE, &damaged);
        let found = open(&disk);
        if found.notices.iter().any(|notice| matches!(notice, Notice::Damaged { .. })) {
            prop_assert_eq!(found.paper, with_light());
            prop_assert!(disk.holds(&damaged));
        }
    }

    #[test]
    fn a_file_cut_short_is_always_found(place in any::<prop::sample::Index>()) {
        let disk = Arc::new(twice_written());
        let whole = bytes(Theme::Dark);
        // Without the line end behind it, it is still whole.
        let cut = &whole[..place.index(whole.len() - 1)];
        disk.put(FILE, cut);
        let found = open(&disk);
        prop_assert_eq!(found.paper, with_light());
        prop_assert!(disk.holds(cut));
    }

    #[test]
    fn any_bytes_can_be_read(bytes in proptest::collection::vec(any::<u8>(), 0..200)) {
        let _ = parse::<Settings>(&bytes, &[]);
        let _ = parse::<State>(&bytes, &[]);
    }
}

fn with_light() -> Settings {
    with(Theme::Light)
}
