//! Hears what the system tells and sorts it. Runs in the thread of the system's watcher, so it is quick: a glance at the path, and at most one look
//! at what kind of thing it is.

use std::{
    collections::HashMap,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::Arc,
};

use notify::{
    EventKind,
    event::{CreateKind, ModifyKind, RemoveKind, RenameMode},
};

use crate::{
    event::Changes,
    folders::is_folder,
    place::{Layout, Spot, repo_path},
    shared::{News, Shared},
    system,
    watch::Ignores,
};

/// So many answers about folders are kept.
const ANSWERS_MOST: usize = 20_000;

/// Whether `git` ignores something, by its path from the root.
///
/// If the caller's function panics nothing is ignored: an event too many does no harm, and the thread of the system's watcher must not end.
pub(crate) fn is_ignored(ignores: &Ignores, path: &Path, is_folder: bool) -> bool {
    let Some(path) = repo_path(path) else { return false };
    catch_unwind(AssertUnwindSafe(|| ignores(&path, is_folder))).unwrap_or(false)
}

pub(crate) struct Ears {
    layout: Arc<Layout>,
    shared: Arc<Shared>,
    ignores: Ignores,
    /// Which folders are ignored, asked under these rules.
    answers: HashMap<PathBuf, bool>,
    rules: u64,
}

impl notify::EventHandler for Ears {
    fn handle_event(&mut self, event: notify::Result<notify::Event>) {
        match event {
            Ok(event) if event.need_rescan() => self.shared.hear(News { is_incomplete: true, ..News::default() }),
            Ok(event) if event.kind.is_access() => {}
            Ok(event) => event.paths.iter().for_each(|path| self.sort(event.kind, path)),
            Err(error) => self.shared.hear(News { failure: Some(error.to_string()), ..News::default() }),
        }
    }
}

impl Ears {
    pub(crate) fn new(layout: Arc<Layout>, shared: Arc<Shared>, ignores: Ignores) -> Self {
        let rules = shared.rules();
        Self { layout, shared, ignores, answers: HashMap::new(), rules }
    }

    fn sort(&mut self, kind: EventKind, path: &Path) {
        let layout = Arc::clone(&self.layout);
        let changes_names =
            !matches!(kind, EventKind::Modify(ModifyKind::Any | ModifyKind::Data(_) | ModifyKind::Metadata(_) | ModifyKind::Other));
        match layout.spot(path) {
            Spot::Root if changes_names => self.shared.hear(News { is_root_touched: true, ..News::default() }),
            // A folder counts as changed when something in it came or went, which is told by itself.
            Spot::Root | Spot::Elsewhere => {}
            Spot::Git(changes) => {
                // The Git folder of a repository inside this one is ignored like any folder of the tree.
                if (!changes_names && (changes.is_empty() || is_folder(path)))
                    || layout.inner(path).is_some_and(|inner| self.is_in_ignored(inner))
                {
                    return;
                }
                let mut news = News { changes, ..News::default() };
                // Folders that mean nothing themselves can have something in them that does. Git writes many lock files and never such a folder.
                if changes_names && !system::WHOLE_TREES && path.extension().is_none_or(|kind| kind != "lock") {
                    note_folder(&mut news, kind, path);
                }
                if news != News::default() {
                    self.shared.hear(news);
                }
            }
            Spot::Tree(inner) => self.sort_tree(kind, changes_names, path, inner),
        }
    }

    fn sort_tree(&mut self, kind: EventKind, changes_names: bool, path: &Path, inner: &Path) {
        if self.is_in_ignored(inner) {
            return;
        }
        let is_folder = match kind {
            // Only files have content.
            EventKind::Modify(ModifyKind::Data(_)) | EventKind::Create(CreateKind::File) | EventKind::Remove(RemoveKind::File) => false,
            EventKind::Create(CreateKind::Folder) | EventKind::Remove(RemoveKind::Folder) => true,
            _ => is_folder(path),
        };
        if (is_folder && !changes_names) || is_ignored(&self.ignores, inner, is_folder) {
            return;
        }
        let mut news = News { changes: Changes::WORKING_TREE, ..News::default() };
        if inner.file_name().is_some_and(|name| name == ".gitignore") {
            news.changes |= Changes::IGNORE_RULES;
        }
        if changes_names {
            note_folder(&mut news, kind, path);
        }
        self.shared.hear(news);
    }

    /// Whether one of the folders above is ignored: then all in it is.
    fn is_in_ignored(&mut self, inner: &Path) -> bool {
        let rules = self.shared.rules();
        if rules != self.rules || self.answers.len() > ANSWERS_MOST {
            self.rules = rules;
            self.answers.clear();
        }
        let Some(folder) = inner.parent().filter(|folder| !folder.as_os_str().is_empty()) else { return false };
        if let Some(answer) = self.answers.get(folder) {
            return *answer;
        }
        let answer = self.is_in_ignored(folder) || is_ignored(&self.ignores, folder, true);
        self.answers.insert(folder.to_owned(), answer);
        answer
    }
}

/// Notes a folder that came or went. Where one watch covers a tree, one that went needs nothing.
fn note_folder(news: &mut News, kind: EventKind, path: &Path) {
    match kind {
        EventKind::Remove(RemoveKind::File) | EventKind::Create(CreateKind::File) => {}
        // What moved away tells not what it was.
        EventKind::Remove(_) | EventKind::Modify(ModifyKind::Name(RenameMode::From)) => {
            if !system::WHOLE_TREES {
                news.gone.push(path.to_owned());
            }
        }
        _ if is_folder(path) => news.new_folders.push(path.to_owned()),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use std::{
        sync::atomic::{AtomicUsize, Ordering},
        time::{Duration, Instant},
    };

    use asya_for_git_model::RepoPath;
    use notify::{
        Event, EventHandler as _,
        event::{DataChange, Flag, MetadataKind},
    };

    use super::*;
    use crate::{calm::Calm, shared::Step};

    const CHANGED: EventKind = EventKind::Modify(ModifyKind::Data(DataChange::Any));

    struct Heard {
        ears: Ears,
        shared: Arc<Shared>,
    }

    /// `target` is ignored, as a folder only.
    fn heard(root: &Path) -> Heard {
        with(root, Arc::new(|path: &RepoPath, is_folder: bool| is_folder && path.as_bytes() == b"target"))
    }

    fn with(root: &Path, ignores: Ignores) -> Heard {
        let layout = Layout { worktree: Some(root.to_owned()), git_dir: root.join(".git"), common_dir: root.join(".git") };
        let calm = Calm::new(Duration::ZERO, Duration::ZERO, Duration::ZERO);
        let shared = Arc::new(Shared::new(calm));
        Heard { ears: Ears::new(Arc::new(layout), Arc::clone(&shared), ignores), shared }
    }

    impl Heard {
        fn hear(&mut self, kind: EventKind, path: impl Into<PathBuf>) -> News {
            self.ears.handle_event(Ok(Event::new(kind).add_path(path.into())));
            self.news()
        }

        fn news(&self) -> News {
            match self.shared.step(Instant::now(), None) {
                Step::Tell(news) => news,
                _ => News::default(),
            }
        }
    }

    #[test]
    fn files_are_told_by_where_they_are() {
        let mut heard = heard(Path::new("/r"));
        assert_eq!(heard.hear(CHANGED, "/r/src/bow.c").changes, Changes::WORKING_TREE);
        assert_eq!(heard.hear(CHANGED, "/r/.git/index").changes, Changes::INDEX);
        assert_eq!(heard.hear(CHANGED, "/r/src/.gitignore").changes, Changes::WORKING_TREE | Changes::IGNORE_RULES);
        assert_eq!(heard.hear(CHANGED, "/r/.git/objects/ab/cd"), News::default());
        assert_eq!(heard.hear(CHANGED, "/elsewhere"), News::default());
        assert_eq!(heard.hear(EventKind::Access(notify::event::AccessKind::Any), "/r/src/bow.c"), News::default());
    }

    #[test]
    fn what_is_ignored_is_not_told() {
        let mut heard = heard(Path::new("/r"));
        assert_eq!(heard.hear(CHANGED, "/r/target/debug/deps/bow.o"), News::default());
        assert_eq!(heard.hear(CHANGED, "/r/target/rope/.git/HEAD"), News::default());
        assert_eq!(heard.hear(EventKind::Create(CreateKind::Folder), "/r/target"), News::default());
        assert_eq!(heard.hear(CHANGED, "/r/target").changes, Changes::WORKING_TREE, "a file of that name is not ignored");
        assert_eq!(heard.hear(CHANGED, "/r/src/target/bow.o").changes, Changes::WORKING_TREE);
    }

    #[test]
    fn a_folder_is_asked_about_once_until_the_rules_change() {
        let asked = Arc::new(AtomicUsize::new(0));
        let mut heard = with(Path::new("/r"), {
            let asked = Arc::clone(&asked);
            Arc::new(move |path: &RepoPath, _: bool| {
                asked.fetch_add(1, Ordering::Relaxed);
                path.as_bytes() == b"build"
            })
        });
        for number in 0..50 {
            heard.hear(CHANGED, format!("/r/build/{number}"));
        }
        assert_eq!(asked.load(Ordering::Relaxed), 1);
        heard.shared.rules_changed();
        assert!(heard.news().are_rules_new);
        heard.hear(CHANGED, "/r/build/1");
        assert_eq!(asked.load(Ordering::Relaxed), 2);
    }

    #[test]
    fn a_question_that_panics_ignores_nothing() {
        let mut heard = with(Path::new("/r"), Arc::new(|_: &RepoPath, _: bool| panic!("on purpose")));
        assert_eq!(heard.hear(CHANGED, "/r/src/bow.c").changes, Changes::WORKING_TREE);
    }

    #[test]
    fn a_folder_that_only_looks_changed_is_not_told() {
        let root = tempfile::tempdir().unwrap();
        for folder in ["src", ".git/refs/heads"] {
            std::fs::create_dir_all(root.path().join(folder)).unwrap();
            let kind = EventKind::Modify(ModifyKind::Metadata(MetadataKind::Any));
            assert_eq!(heard(root.path()).hear(kind, root.path().join(folder)), News::default());
            let kind = EventKind::Modify(ModifyKind::Any);
            assert_eq!(heard(root.path()).hear(kind, root.path().join(folder)), News::default());
        }
    }

    #[test]
    fn the_roots_are_watched_over() {
        let mut heard = heard(Path::new("/r"));
        assert!(heard.hear(EventKind::Remove(RemoveKind::Folder), "/r").is_root_touched);
        assert!(heard.hear(EventKind::Modify(ModifyKind::Name(RenameMode::From)), "/r/.git").is_root_touched);
        assert_eq!(heard.hear(EventKind::Modify(ModifyKind::Any), "/r"), News::default());
    }

    #[test]
    fn what_the_system_left_out_is_noted() {
        let mut heard = heard(Path::new("/r"));
        heard.ears.handle_event(Ok(Event::new(EventKind::Other).set_flag(Flag::Rescan)));
        assert!(heard.news().is_incomplete);
        heard.ears.handle_event(Err(notify::Error::generic("no more")));
        assert_eq!(heard.news().failure.as_deref(), Some("no more"));
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn folders_that_come_and_go_are_noted() {
        let root = tempfile::tempdir().unwrap();
        let folder = root.path().join("new");
        std::fs::create_dir(&folder).unwrap();
        let mut heard = heard(root.path());
        assert_eq!(heard.hear(EventKind::Modify(ModifyKind::Name(RenameMode::To)), &folder).new_folders, std::slice::from_ref(&folder));
        assert_eq!(heard.hear(EventKind::Create(CreateKind::Folder), &folder).new_folders, std::slice::from_ref(&folder));
        assert_eq!(heard.hear(EventKind::Remove(RemoveKind::Folder), &folder).gone, std::slice::from_ref(&folder));
        assert_eq!(heard.hear(EventKind::Modify(ModifyKind::Name(RenameMode::From)), &folder).gone, [folder]);
        let inner = root.path().join("rope/.git");
        std::fs::create_dir_all(&inner).unwrap();
        assert_eq!(heard.hear(EventKind::Create(CreateKind::Folder), &inner).new_folders, [inner]);
    }

    #[cfg(target_os = "linux")]
    #[test]
    fn folders_of_the_git_folder_are_noted_too() {
        let root = tempfile::tempdir().unwrap();
        let mut heard = heard(root.path());
        for (name, changes) in [("refs/heads/fix", Changes::REFS), ("modules/rope", Changes::NONE), ("rebase-merge", Changes::HEAD)] {
            let folder = root.path().join(".git").join(name);
            std::fs::create_dir_all(&folder).unwrap();
            let came = News { changes, new_folders: vec![folder.clone()], ..News::default() };
            assert_eq!(heard.hear(EventKind::Create(CreateKind::Folder), &folder), came);
            let went = News { changes, gone: vec![folder.clone()], ..News::default() };
            assert_eq!(heard.hear(EventKind::Remove(RemoveKind::Folder), &folder), went);
            assert_eq!(heard.hear(EventKind::Modify(ModifyKind::Name(RenameMode::From)), &folder), went);
        }
        let lock = root.path().join(".git/index.lock");
        assert_eq!(heard.hear(EventKind::Modify(ModifyKind::Name(RenameMode::From)), lock), News::default());
    }
}
