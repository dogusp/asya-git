//! What differs, and whole contents.

#![allow(clippy::unwrap_used, clippy::panic, reason = "a failing step of a test is a failing test")]

mod common;

use asya_for_git_git::{Compared, Content, DiffOptions, MergePreview, ReadDiff, Repository, STASH_MARK, Seen, Source, Wanted};
use asya_for_git_model::{ChangeKind, DiffContent, LineKind, NotShown, ObjectId, Revision};
use common::{Harbour, PATTERN, object, path};

fn wanted(name: &str) -> Wanted {
    Wanted { path: path(name), from: None, kind: ChangeKind::Modified, untracked: false }
}

async fn one(repository: &Repository, compared: &Compared, file: &Wanted) -> ReadDiff {
    let mut diffs = repository.diff(compared, file, &DiffOptions::default()).await.unwrap();
    assert_eq!(diffs.len(), 1, "{diffs:?}");
    diffs.remove(0)
}

/// The changed lines, as `+new` and `-old`.
fn lines(diff: &ReadDiff) -> Vec<String> {
    let DiffContent::Text { hunks, .. } = &diff.file().content else { panic!("{diff:?}") };
    let changed = hunks.iter().flat_map(|hunk| &hunk.lines).filter(|line| line.kind != LineKind::Context);
    changed
        .map(|line| format!("{}{}", if line.kind == LineKind::Added { '+' } else { '-' }, String::from_utf8_lossy(&line.bytes)))
        .collect()
}

#[tokio::test]
async fn the_working_tree_whatever_is_staged_and_set() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n2\n3\n");
    boat.commit("One");
    for (key, value) in [("diff.noprefix", "true"), ("color.ui", "always"), ("diff.external", "false"), ("diff.context", "0")] {
        boat.git(&["config", key, value]);
    }
    boat.write("a", "1\nstaged\n3\n");
    boat.git(&["add", "a"]);
    boat.write("a", "1\nstaged\n3\nmore\n");
    let repository = harbour.open(&boat).await;
    let diff = one(&repository, &Compared::WorkingTree, &wanted("a")).await;
    assert_eq!(lines(&diff), ["-2", "+staged", "+more"]);
    assert!(diff.lines_can_be_chosen());
    let files = repository.files(&Compared::WorkingTree).await.unwrap();
    assert_eq!((files.len(), files[0].lines), (1, Some((2, 1))));
}

#[tokio::test]
async fn before_the_first_commit() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &["--object-format=sha256"]);
    boat.write("a", "1\n");
    boat.git(&["add", "a"]);
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    let diff = one(&repository, &Compared::WorkingTree, &Wanted::from(&status.changes[0])).await;
    assert_eq!((lines(&diff), diff.file().kind), (vec!["+1".to_owned()], ChangeKind::Added));
}

#[tokio::test]
async fn new_files_that_git_does_not_know() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.commit("One");
    boat.write("-", "dash\n");
    boat.write("--output=x", "option\n");
    let star = &format!("star {PATTERN}");
    boat.write(star, "star\n");
    boat.write("empty", "");
    boat.write("picture", b"\x00\x01\x02");
    boat.write("nested/file", "x");
    boat.git(&["init", "-q", "nested"]);
    let repository = harbour.open(&boat).await;
    let new = |name: &str| Wanted { untracked: true, kind: ChangeKind::Added, ..wanted(name) };
    for (name, line) in [("-", "+dash"), ("--output=x", "+option"), (star.as_str(), "+star")] {
        let diff = one(&repository, &Compared::WorkingTree, &new(name)).await;
        assert_eq!((lines(&diff), &diff.file().path, diff.file().kind), (vec![line.to_owned()], &path(name), ChangeKind::Added));
        assert!(diff.lines_can_be_chosen());
    }
    assert!(!common::exists(&boat.root.join("x")));
    assert_eq!(
        one(&repository, &Compared::WorkingTree, &new("empty")).await.file().content,
        DiffContent::Text { hunks: Vec::new(), long_lines: false }
    );
    let picture = one(&repository, &Compared::WorkingTree, &new("picture")).await;
    assert_eq!(picture.file().content, DiffContent::Binary { old: None, new: Some(3) });
    let nested = one(&repository, &Compared::WorkingTree, &new("nested")).await;
    assert!(matches!(nested.file().content, DiffContent::Submodule { .. }));
    assert_eq!(repository.diff(&Compared::WorkingTree, &new("gone"), &DiffOptions::default()).await.unwrap(), []);
}

#[tokio::test]
async fn renamed_and_binary_files() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("old", "1\n2\n3\n4\n5\n6\n7\n8\n");
    boat.write("picture", b"\x00\x01");
    boat.commit("One");
    boat.git(&["mv", "old", "new"]);
    boat.write("new", "1\n2\n3\n4\n5\n6\n7\neight\n");
    boat.write("picture", b"\x00\x01\x02");
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    let renamed = one(&repository, &Compared::WorkingTree, &Wanted::from(&status.changes[0])).await;
    assert_eq!((renamed.file().from.clone(), lines(&renamed)), (Some(path("old")), vec!["-8".to_owned(), "+eight".to_owned()]));
    let picture = one(&repository, &Compared::WorkingTree, &Wanted::from(&status.changes[1])).await;
    assert_eq!(picture.file().content, DiffContent::Binary { old: Some(2), new: Some(3) });
    assert!(!picture.lines_can_be_chosen());

    let two = boat.commit("Two");
    let files = repository.files(&Compared::Commit(two.clone())).await.unwrap();
    assert_eq!(files.iter().map(|file| file.kind).collect::<Vec<_>>(), [ChangeKind::Renamed, ChangeKind::Modified]);
    let picture = one(&repository, &Compared::Commit(two), &Wanted::from(&files[1])).await;
    assert_eq!(picture.file().content, DiffContent::Binary { old: Some(2), new: Some(3) });
    let bytes = repository.blob(files[1].new.as_ref().unwrap(), 10).await.unwrap();
    assert_eq!(bytes, Some(Content::Bytes(b"\x00\x01\x02".to_vec())));
}

#[tokio::test]
async fn hidden_whitespace_takes_the_choice_away() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n2\n");
    boat.commit("One");
    boat.write("a", "  1\nzwei\n");
    let options = DiffOptions { hide_whitespace: true, ..DiffOptions::default() };
    let repository = harbour.open(&boat).await;
    let diffs = repository.diff(&Compared::WorkingTree, &wanted("a"), &options).await.unwrap();
    assert_eq!(lines(&diffs[0]), ["-2", "+zwei"]);
    assert!(!diffs[0].lines_can_be_chosen());
}

#[tokio::test]
async fn commits_merges_and_ranges() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    let first = boat.commit("One");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("side", "s\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "2\n");
    let main = boat.commit("Main");
    boat.git(&["merge", "-q", "--no-edit", "side"]);
    let merge = boat.id("HEAD");
    let repository = harbour.open(&boat).await;
    let names =
        async |compared: Compared| repository.files(&compared).await.unwrap().iter().map(|file| file.path.to_string()).collect::<Vec<_>>();
    assert_eq!(names(Compared::Commit(first.clone())).await, ["a"]);
    assert_eq!(names(Compared::Commit(merge)).await, ["side"]);
    assert_eq!(names(Compared::Between(object(&main), object(&side))).await, ["a", "side"]);
    assert_eq!(names(Compared::SinceParted(object(&main), object(&side))).await, ["side"]);
    let diff = one(&repository, &Compared::Commit(first), &wanted("a")).await;
    assert_eq!(lines(&diff), ["+1"]);
    assert!(!diff.lines_can_be_chosen());
}

/// Several commits are shown as one change from the parent of the oldest, and the very first commit has none.
#[tokio::test]
async fn a_range_can_begin_with_the_first_commit() {
    for format in ["sha1", "sha256"] {
        let harbour = Harbour::new();
        let boat = harbour.init("a", &[&format!("--object-format={format}")]);
        boat.write("a", "1\n");
        let first = boat.commit("One");
        boat.write("b", "2\n");
        let second = boat.commit("Two");
        boat.write("c", "3\n");
        let third = boat.commit("Three");
        let repository = harbour.open(&boat).await;
        let since = |id: &ObjectId| Compared::Between(Revision::Parent(id.clone(), 1), Revision::Object(third.clone()));
        for (oldest, expected) in [(&first, &["a", "b", "c"][..]), (&second, &["b", "c"])] {
            let files = repository.files(&since(oldest)).await.unwrap();
            assert_eq!(files.iter().map(|file| file.path.to_string()).collect::<Vec<_>>(), expected, "{format}");
        }
        assert_eq!(lines(&one(&repository, &since(&first), &wanted("a")).await), ["+1"], "{format}");
    }
}

#[tokio::test]
async fn a_stash_with_its_new_files() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.write("a", "2\n");
    boat.write("new", "n\n");
    boat.git(&["stash", "push", "-q", "--include-untracked", "-m", &format!("{STASH_MARK}main")]);
    let repository = harbour.open(&boat).await;
    let stash = Compared::Stash(boat.id("stash@{0}"));
    let files = repository.files(&stash).await.unwrap();
    assert_eq!(files.iter().map(|file| file.path.clone()).collect::<Vec<_>>(), [path("a"), path("new")]);
    assert_eq!(lines(&one(&repository, &stash, &wanted("a")).await), ["-1", "+2"]);
    assert_eq!(lines(&one(&repository, &stash, &wanted("new")).await), ["+n"]);
    let whole = repository.new_side(&stash, &wanted("new"), 10).await.unwrap();
    assert_eq!(whole, Some(Content::Bytes(b"n\n".to_vec())));
}

#[tokio::test]
async fn too_much_is_not_shown() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("One");
    boat.write("a", "a long line of text\n".repeat(200_000));
    let mut options = DiffOptions::default();
    options.limits.bytes_large = 1_000;
    options.limits.bytes_max = 10_000;
    let repository = harbour.open(&boat).await;
    for file in [wanted("a"), Wanted { untracked: true, ..wanted("a") }] {
        let diffs = repository.diff(&Compared::WorkingTree, &file, &options).await.unwrap();
        assert!(matches!(diffs[0].file().content, DiffContent::NotShown(NotShown::TooLarge(_))), "{:?}", diffs[0].file().kind);
    }
}

#[tokio::test]
async fn whole_files_from_everywhere() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a b", "1\n");
    boat.commit("One");
    boat.write("a b", "2\n");
    boat.git(&["add", "a b"]);
    boat.write("a b", "3\n");
    let repository = harbour.open(&boat).await;
    let read = async |source: Source, name: &str| repository.file(&source, &path(name), 2).await.unwrap();
    assert_eq!(read(Source::At(Revision::Head), "a b").await, Some(Content::Bytes(b"1\n".to_vec())));
    assert_eq!(read(Source::Index, "a b").await, Some(Content::Bytes(b"2\n".to_vec())));
    assert_eq!(read(Source::WorkingTree, "a b").await, Some(Content::Bytes(b"3\n".to_vec())));
    for source in [Source::At(Revision::Head), Source::Index, Source::WorkingTree] {
        assert_eq!(repository.file(&source, &path("none"), 2).await.unwrap(), None);
        assert_eq!(repository.file(&source, &path("a b"), 1).await.unwrap(), Some(Content::TooLarge(2)));
    }
}

/// Git compares what it would store. A file with the line ends of Windows has others on the disk.
#[tokio::test]
async fn the_new_side_is_what_git_compared() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".gitattributes", "* text=auto\n");
    boat.write("a", "1\n2\n3\n");
    boat.commit("One");
    let repository = harbour.open(&boat).await;
    let new = async || repository.new_side(&Compared::WorkingTree, &wanted("a"), 100).await.unwrap();
    boat.write("a", "1\r\nzwei\r\n3\r\n");
    assert_eq!(new().await, Some(Content::Bytes(b"1\nzwei\n3\n".to_vec())));
    boat.write("a", "1\n2\n3\n");
    assert_eq!(new().await, Some(Content::Bytes(b"1\n2\n3\n".to_vec())));
}

#[tokio::test]
async fn a_conflict_is_marked() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a", "1\n");
    boat.commit("Base");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("a", "side\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    boat.write("a", "main\n");
    let main = boat.commit("Main");
    let repository = harbour.open(&boat).await;
    let preview = repository.merge_preview(&object(&main), &object(&side)).await.unwrap();
    assert!(matches!(preview, MergePreview::Conflicts { files, .. } if files == [path("a")]));
    boat.try_git(&["merge", "side"]);
    let status = repository.status(10).await.unwrap().status;
    let diff = one(&repository, &Compared::WorkingTree, &Wanted::from(&status.changes[0])).await;
    assert_eq!((diff.file().kind, diff.lines_can_be_chosen()), (ChangeKind::Conflicted, false));
}

#[tokio::test]
async fn a_merge_is_seen_before_it_is_made() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    let first = boat.commit("One");
    boat.write("a", "1\n");
    let second = boat.commit("Two");
    boat.git(&["checkout", "-q", "--orphan", "other"]);
    let other = boat.commit("Alone");
    let repository = harbour.open(&boat).await;
    let clean = repository.merge_preview(&object(&first), &object(&second)).await.unwrap();
    assert_eq!(clean, MergePreview::Clean(boat.id(&format!("{second}^{{tree}}"))));
    assert_eq!(repository.merge_preview(&object(&first), &object(&other)).await.unwrap(), MergePreview::Unrelated);
}

/// `git diff HEAD` calls such a file deleted, though it is there and nothing of it is lost.
#[tokio::test]
async fn a_file_taken_out_of_the_index_is_compared_as_it_is() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("a b", "1\n2\n");
    boat.commit("One");
    boat.git(&["rm", "-q", "--cached", "a b"]);
    boat.write("a b", "1\ntwo\n");
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    let diff = one(&repository, &Compared::WorkingTree, &Wanted::from(&status.changes[0])).await;
    assert_eq!((lines(&diff), diff.file().kind), (vec!["-2".to_owned(), "+two".to_owned()], ChangeKind::Modified));
    assert!(diff.lines_can_be_chosen() && repository.is_as_seen(&diff).await.unwrap());
}

/// What a patch is made from has to be what stands on the disk, with other line ends and for new and deleted files too.
#[tokio::test]
async fn a_file_that_changed_since_is_noticed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write(".gitattributes", "* text=auto\n");
    boat.write("known", "1\n");
    boat.write("deleted", "1\n");
    boat.commit("One");
    boat.write("known", "2\r\n");
    boat.write("new", "3\r\n");
    std::fs::remove_file(boat.root.join("deleted")).unwrap();
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    assert_eq!(status.changes.len(), 3);
    for change in &status.changes {
        let diff = one(&repository, &Compared::WorkingTree, &Wanted::from(change)).await;
        assert_eq!(matches!(diff.seen(), Some(Seen::Gone)), change.kind == ChangeKind::Deleted);
        assert!(diff.lines_can_be_chosen() && repository.is_as_seen(&diff).await.unwrap(), "{}", change.path);
        boat.write(&change.path.to_string(), "something else\n");
        assert!(!repository.is_as_seen(&diff).await.unwrap(), "{}", change.path);
    }
    let old = one(&repository, &Compared::Commit(boat.id("HEAD")), &wanted("known")).await;
    assert!(old.seen().is_none() && !repository.is_as_seen(&old).await.unwrap());
}

/// Git says no mode of a file with only another name, and none is read from a patch that was too long.
#[tokio::test]
async fn both_modes_are_always_known() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("old", "1\n2\n3\n");
    boat.write("long", "1\n");
    boat.commit("One");
    boat.git(&["mv", "old", "renamed"]);
    boat.write("long", "a long line of text\n".repeat(200_000));
    boat.write("new", "a long line of text\n".repeat(200_000));
    let mut options = DiffOptions::default();
    options.limits.bytes_large = 1_000;
    options.limits.bytes_max = 10_000;
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    let ordinary = Some(0o100_644);
    for (change, before) in status.changes.iter().zip([ordinary, None, ordinary]) {
        let diffs = repository.diff(&Compared::WorkingTree, &Wanted::from(change), &options).await.unwrap();
        assert_eq!((diffs.len(), diffs[0].file().modes), (1, (before, ordinary)), "{}", change.path);
        assert!(!diffs[0].lines_can_be_chosen());
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_link_can_only_be_chosen_whole() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("became", "text\n");
    boat.commit("One");
    std::fs::remove_file(boat.root.join("became")).unwrap();
    for name in ["became", "new"] {
        std::os::unix::fs::symlink("nowhere", boat.root.join(name)).unwrap();
    }
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    for (change, count) in status.changes.iter().zip([2, 1]) {
        let diffs = repository.diff(&Compared::WorkingTree, &Wanted::from(change), &DiffOptions::default()).await.unwrap();
        assert_eq!(diffs.len(), count, "{}", change.path);
        assert!(diffs.iter().all(|diff| diff.file().kind == change.kind && !diff.lines_can_be_chosen()));
    }
}

/// With a filter, as Git LFS is one, Git stores something else than what stands on the disk. The diff and its mark are of what is stored. The filter
/// is a stand-in, so that the test needs no Git LFS.
#[cfg(unix)]
#[tokio::test]
async fn a_filtered_file_is_compared_as_it_is_stored() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "filter.lfs.clean", "sed s/^/pointer-/"]);
    boat.git(&["config", "filter.lfs.smudge", "sed s/^pointer-//"]);
    boat.write(".gitattributes", "*.big filter=lfs\n");
    boat.write("a.big", "1\n");
    boat.commit("One");
    boat.write("a.big", "2\n");
    let repository = harbour.open(&boat).await;
    let diff = one(&repository, &Compared::WorkingTree, &wanted("a.big")).await;
    assert_eq!(lines(&diff), ["-pointer-1", "+pointer-2"]);
    assert!(repository.is_as_seen(&diff).await.unwrap());
    let new = repository.new_side(&Compared::WorkingTree, &wanted("a.big"), 100).await.unwrap();
    assert_eq!(new, Some(Content::Bytes(b"pointer-2\n".to_vec())));
    // A patch of what is stored would not fit what stands on the disk.
    assert!(!diff.lines_can_be_chosen());
    boat.write("a.big", "3\n");
    assert!(!repository.is_as_seen(&diff).await.unwrap());
}

/// Git stores the same as before, and yet the user has written something: it must not be taken for what was seen.
#[cfg(unix)]
#[tokio::test]
async fn a_change_that_a_filter_drops_is_noticed() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.git(&["config", "filter.own.clean", "grep -v secret"]);
    boat.write(".gitattributes", "notes filter=own\n");
    boat.write("notes", "1\n");
    boat.commit("One");
    boat.write("notes", "2\n");
    let repository = harbour.open(&boat).await;
    let diff = one(&repository, &Compared::WorkingTree, &wanted("notes")).await;
    assert!(repository.is_as_seen(&diff).await.unwrap() && !diff.lines_can_be_chosen());
    boat.write("notes", "2\nsecret\n");
    assert_eq!(lines(&one(&repository, &Compared::WorkingTree, &wanted("notes")).await), lines(&diff));
    assert!(!repository.is_as_seen(&diff).await.unwrap());
}

/// The status compares the index with the commit and finds another name; the diff compares the disk with it and finds a new file.
#[tokio::test]
async fn a_file_renamed_and_then_rewritten_is_shown_as_the_diff_says() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    boat.write("old", "1\n2\n3\n4\n5\n6\n7\n8\n");
    boat.commit("One");
    boat.git(&["mv", "old", "new"]);
    boat.write("new", "something\nelse\n");
    let repository = harbour.open(&boat).await;
    let status = repository.status(10).await.unwrap().status;
    assert_eq!((status.changes[0].kind, status.changes[0].from.clone()), (ChangeKind::Renamed, Some(path("old"))));
    let diff = one(&repository, &Compared::WorkingTree, &Wanted::from(&status.changes[0])).await;
    assert_eq!((diff.file().kind, diff.file().from.clone()), (ChangeKind::Added, None));
    assert_eq!(lines(&diff), ["+something", "+else"]);
    assert!(!diff.lines_can_be_chosen());
}

/// One side moved a folder to two places, the other put a new file into it. Git names no file, but it does not merge either.
#[tokio::test]
async fn a_conflict_without_a_file_is_one() {
    let harbour = Harbour::new();
    let boat = harbour.init("a", &[]);
    for name in ["z/1", "z/2", "z/3", "z/4"] {
        boat.write(name, format!("{name}\nlong enough to be known again\n"));
    }
    boat.commit("Base");
    boat.git(&["checkout", "-q", "-b", "side"]);
    boat.write("z/5", "new\n");
    let side = boat.commit("Side");
    boat.git(&["checkout", "-q", "main"]);
    for (from, to) in [("z/1", "x/1"), ("z/2", "x/2"), ("z/3", "y/3"), ("z/4", "y/4")] {
        std::fs::create_dir_all(boat.root.join(to).parent().unwrap()).unwrap();
        boat.git(&["mv", from, to]);
    }
    let main = boat.commit("Main");
    let preview = harbour.open(&boat).await.merge_preview(&object(&main), &object(&side)).await.unwrap();
    assert!(matches!(preview, MergePreview::Conflicts { files, .. } if files.is_empty()));
}
