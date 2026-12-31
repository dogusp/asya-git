use std::fs;

use super::*;
use crate::calm::Calm;

struct Scene {
    root: tempfile::TempDir,
    shared: Arc<Shared>,
}

impl Scene {
    fn new(folders: &[&str]) -> Self {
        let root = tempfile::tempdir().unwrap();
        for folder in [".git/refs", ".git/objects/ab"].iter().chain(folders) {
            fs::create_dir_all(root.path().join(folder)).unwrap();
        }
        let calm = Calm::new(Duration::ZERO, Duration::ZERO, Duration::ZERO);
        Self { root, shared: Arc::new(Shared::new(calm)) }
    }

    fn path(&self, name: &str) -> PathBuf {
        self.root.path().canonicalize().unwrap().join(name)
    }

    fn open(&self, ignores: Ignores, most: usize) -> Eyes {
        let git = self.path(".git");
        let layout = Layout { worktree: Some(git.parent().unwrap().to_owned()), git_dir: git.clone(), common_dir: git };
        Eyes::open(layout, Arc::clone(&self.shared), ignores, Some(most))
    }
}

fn nothing_ignored() -> Ignores {
    Arc::new(|_: &asya_for_git_model::RepoPath, _: bool| false)
}

fn there(changes: Changes, reach: &Reach) -> Looked {
    Looked::There { changes, reach: reach.clone() }
}

#[test]
fn a_repository_that_is_gone_is_told() {
    let scene = Scene::new(&[]);
    let mut eyes = scene.open(nothing_ignored(), 100);
    assert!(!eyes.is_gone());
    let news = News { changes: Changes::INDEX, ..News::default() };
    assert_eq!(eyes.look(&news), there(Changes::INDEX, &Reach::Whole));
    fs::remove_dir_all(scene.path(".git")).unwrap();
    assert!(eyes.is_gone());
    assert_eq!(eyes.look(&news), Looked::Gone);
}

#[test]
fn what_was_missed_may_be_anything() {
    let scene = Scene::new(&["a"]);
    let mut eyes = scene.open(nothing_ignored(), 100);
    let news = News { is_incomplete: true, ..News::default() };
    assert_eq!(eyes.look(&news), there(Changes::ALL, &Reach::Whole));
    let news = News { is_root_touched: true, ..News::default() };
    assert_eq!(eyes.look(&news), there(Changes::ALL, &Reach::Whole));
}

#[test]
fn a_watcher_that_fails_again_and_again_is_given_up() {
    let scene = Scene::new(&["a"]);
    let mut eyes = scene.open(nothing_ignored(), 100);
    let news = News { failure: Some("no more".to_owned()), ..News::default() };
    assert_eq!(eyes.look(&news), there(Changes::ALL, &Reach::Whole), "once it is begun anew");
    let nothing = Reach::Nothing(Why::System("no more".to_owned()));
    assert_eq!(eyes.look(&news), there(Changes::ALL, &nothing));
    let news = News { is_incomplete: true, ..News::default() };
    assert_eq!(eyes.look(&news), there(Changes::ALL, &nothing));
}

#[test]
fn only_what_stops_all_is_a_refusal() {
    assert_eq!(refusal(notify::Error::path_not_found()), None);
    assert_eq!(refusal(notify::Error::io(io::ErrorKind::PermissionDenied.into())), None);
    assert_eq!(refusal(notify::Error::new(ErrorKind::MaxFilesWatch)), Some(Why::SystemLimit));
    assert_eq!(refusal(notify::Error::generic("no more")), Some(Why::System("no more".to_owned())));
}

#[test]
fn new_rules_let_the_tree_be_read_again() {
    let scene = Scene::new(&["a"]);
    let mut eyes = scene.open(nothing_ignored(), 100);
    assert_eq!(eyes.look(&News { are_rules_new: true, ..News::default() }), there(Changes::WORKING_TREE, &Reach::Whole));
}

#[test]
fn rules_that_come_with_a_folder_are_told() {
    let scene = Scene::new(&["a"]);
    let mut eyes = scene.open(nothing_ignored(), 100);
    fs::create_dir_all(scene.path("moved/deep")).unwrap();
    fs::write(scene.path("moved/deep/.gitignore"), "").unwrap();
    let news = News { changes: Changes::WORKING_TREE, new_folders: vec![scene.path("moved")], ..News::default() };
    assert_eq!(eyes.look(&news), there(Changes::WORKING_TREE | Changes::IGNORE_RULES, &Reach::Whole));
}

#[test]
fn a_look_that_panics_ends_the_watching_and_says_so() {
    let scene = Scene::new(&["a"]);
    let mut eyes = scene.open(nothing_ignored(), 100);
    let looked = eyes.safely(|_| panic!("on purpose"));
    assert!(matches!(looked, Looked::There { changes: Changes::ALL, reach: Reach::Nothing(Why::System(_)) }));
    assert!(eyes.watcher.is_none());
    eyes.ask_again = Some(Instant::now());
    assert_eq!(eyes.look(&News::default()), there(Changes::ALL, &Reach::Whole), "after a while it is tried again");
}

/// Where every folder has a watch of its own.
#[cfg(target_os = "linux")]
mod folder_by_folder {
    use std::sync::atomic::{AtomicBool, Ordering};

    use super::*;

    fn watched(scene: &Scene, eyes: &Eyes) -> Vec<String> {
        let root = scene.path("");
        eyes.watched().iter().map(|folder| folder.strip_prefix(&root).unwrap().to_str().unwrap().to_owned()).collect()
    }

    #[test]
    fn every_folder_that_matters_is_watched() {
        let scene = Scene::new(&["a/b", "c"]);
        let eyes = scene.open(nothing_ignored(), 100);
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a", "a/b", "c"]);
        assert_eq!(eyes.reach(), &Reach::Whole);
    }

    #[test]
    fn no_more_than_allowed() {
        let scene = Scene::new(&["a/b", "c/d", "e/f"]);
        let eyes = scene.open(nothing_ignored(), 6);
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a", "c", "e"], "the nearest to the root");
        assert_eq!(eyes.reach(), &Reach::Partly(Why::TooManyFolders));
    }

    #[test]
    fn a_folder_that_comes_when_all_are_used_is_told() {
        let scene = Scene::new(&["a"]);
        let mut eyes = scene.open(nothing_ignored(), 4);
        assert_eq!(eyes.reach(), &Reach::Whole);
        fs::create_dir(scene.path("b")).unwrap();
        let news = News { changes: Changes::WORKING_TREE, new_folders: vec![scene.path("b")], ..News::default() };
        assert_eq!(eyes.look(&news), there(Changes::WORKING_TREE, &Reach::Partly(Why::TooManyFolders)));
        assert!(!eyes.watched().contains(&scene.path("b")));
    }

    #[test]
    fn with_room_again_all_is_watched_again() {
        let scene = Scene::new(&["a", "b"]);
        let mut eyes = scene.open(nothing_ignored(), 4);
        assert_eq!(eyes.reach(), &Reach::Partly(Why::TooManyFolders));
        fs::remove_dir(scene.path("a")).unwrap();
        let news = News { changes: Changes::WORKING_TREE, gone: vec![scene.path("a")], ..News::default() };
        assert_eq!(eyes.look(&news), there(Changes::WORKING_TREE, &Reach::Whole));
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "b"]);
    }

    #[test]
    fn many_refs_leave_room_for_the_tree() {
        let refs: Vec<_> = (0..20).map(|number| format!(".git/refs/pull/{number}")).collect();
        let scene = Scene::new(&refs.iter().map(|name| &**name).chain(["a", "b"]).collect::<Vec<_>>());
        let eyes = scene.open(nothing_ignored(), 10);
        let watched = watched(&scene, &eyes);
        assert!(watched.len() <= 10 && watched.contains(&"a".to_owned()) && watched.contains(&"b".to_owned()), "{watched:?}");
        assert_eq!(eyes.reach(), &Reach::Partly(Why::TooManyFolders));
    }

    #[test]
    fn a_git_folder_that_comes_back_is_watched_again() {
        for name in [".git/refs/heads/fix", ".git/rebase-merge", ".git/modules/rope"] {
            let scene = Scene::new(&[name]);
            let folder = scene.path(name);
            let mut eyes = scene.open(nothing_ignored(), 100);
            assert!(eyes.watched().contains(&folder));
            fs::remove_dir(&folder).unwrap();
            // The watcher forgets it with the folder.
            eyes.look(&News { gone: vec![folder.clone()], ..News::default() });
            assert!(!eyes.watched().contains(&folder), "{name}");
            fs::create_dir(&folder).unwrap();
            eyes.look(&News { new_folders: vec![folder.clone()], ..News::default() });
            assert!(eyes.watched().contains(&folder), "{name}");
            hears(&scene, &folder);
        }
    }

    #[test]
    fn what_went_and_came_back_at_once_is_watched_again() {
        for are_rules_new in [false, true] {
            let scene = Scene::new(&["a/b"]);
            let mut eyes = scene.open(nothing_ignored(), 100);
            fs::remove_dir_all(scene.path("a")).unwrap();
            fs::create_dir_all(scene.path("a/b")).unwrap();
            eyes.look(&News { gone: vec![scene.path("a")], new_folders: vec![scene.path("a")], are_rules_new, ..News::default() });
            assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a", "a/b"]);
            hears(&scene, &scene.path("a/b"));
        }
    }

    /// Takes what was heard until now, makes a folder in `folder` and waits until that is heard.
    fn hears(scene: &Scene, folder: &Path) {
        std::thread::sleep(Duration::from_millis(100));
        scene.shared.step(Instant::now(), None);
        let new = folder.join("sign");
        fs::create_dir(&new).unwrap();
        wait_for(scene, &new);
    }

    fn wait_for(scene: &Scene, new: &PathBuf) {
        let start = Instant::now();
        loop {
            if let crate::shared::Step::Tell(news) = scene.shared.step(Instant::now(), None)
                && news.new_folders.contains(new)
            {
                return;
            }
            assert!(start.elapsed() < Duration::from_secs(20), "{} was not heard", new.display());
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    #[test]
    fn what_comes_while_a_folder_is_looked_into_is_heard() {
        let scene = Scene::new(&["a/b"]);
        let late = scene.path("a/late");
        let ignores: Ignores = Arc::new({
            let late = late.clone();
            move |path: &asya_for_git_model::RepoPath, _: bool| {
                // Asked when `a` was read already.
                if path.as_bytes() == b"a/b" {
                    let _ = fs::create_dir(&late);
                }
                false
            }
        });
        let _eyes = scene.open(ignores, 100);
        wait_for(&scene, &late);
    }

    #[test]
    fn a_root_that_goes_while_all_is_begun_anew_is_told() {
        let scene = Scene::new(&["a"]);
        let is_time = Arc::new(AtomicBool::new(false));
        let ignores: Ignores = Arc::new({
            let (is_time, git) = (Arc::clone(&is_time), scene.path(".git"));
            move |_: &asya_for_git_model::RepoPath, _: bool| {
                if is_time.load(Ordering::Relaxed) {
                    let _ = fs::remove_dir_all(&git);
                }
                false
            }
        });
        let mut eyes = scene.open(ignores, 100);
        is_time.store(true, Ordering::Relaxed);
        assert_eq!(eyes.look(&News { is_incomplete: true, ..News::default() }), Looked::Gone);
    }

    #[test]
    fn without_a_watch_on_a_root_nothing_is_watched() {
        let scene = Scene::new(&["a"]);
        let mut eyes = scene.open(nothing_ignored(), 100);
        let git = scene.path(".git");
        // The watcher finds nothing there, as with a folder that is closed to the user.
        fs::rename(&git, scene.path("elsewhere")).unwrap();
        eyes.start();
        assert!(matches!(eyes.reach(), Reach::Nothing(_)), "{:?}", eyes.reach());
        assert!(eyes.watched().is_empty());
    }

    #[test]
    fn a_worktree_in_the_shared_folder_is_watched() {
        let scene = Scene::new(&["p/refs", "p/objects", "p/worktrees/main", "p/main/src"]);
        let shared = scene.path("p");
        let layout = Layout { worktree: Some(shared.join("main")), git_dir: shared.join("worktrees/main"), common_dir: shared };
        let eyes = Eyes::open(layout, Arc::clone(&scene.shared), nothing_ignored(), Some(100));
        assert_eq!(watched(&scene, &eyes), ["p", "p/main", "p/main/src", "p/refs", "p/worktrees", "p/worktrees/main"]);
        assert_eq!(eyes.reach(), &Reach::Whole);
    }

    #[test]
    fn folders_that_come_go_and_move_are_followed() {
        let scene = Scene::new(&["a/b", "ab"]);
        let mut eyes = scene.open(nothing_ignored(), 100);
        fs::rename(scene.path("a"), scene.path("z")).unwrap();
        fs::create_dir_all(scene.path("new/deep")).unwrap();
        fs::create_dir_all(scene.path(".git/refs/heads/fix")).unwrap();
        let news = News {
            gone: vec![scene.path("a")],
            new_folders: vec![scene.path("z"), scene.path("new"), scene.path("gone-again"), scene.path(".git/refs/heads")],
            ..News::default()
        };
        assert_eq!(eyes.look(&news), there(Changes::WORKING_TREE | Changes::REFS, &Reach::Whole));
        let expected = ["", ".git", ".git/refs", ".git/refs/heads", ".git/refs/heads/fix", "ab", "new", "new/deep", "z", "z/b"];
        assert_eq!(watched(&scene, &eyes), expected);
    }

    #[test]
    fn new_rules_give_and_take_watches() {
        let scene = Scene::new(&["build/deep", "a"]);
        let is_build_ignored = Arc::new(AtomicBool::new(true));
        let eyes_rule = Arc::clone(&is_build_ignored);
        let ignores: Ignores =
            Arc::new(move |path: &asya_for_git_model::RepoPath, _: bool| path.as_bytes() == b"build" && eyes_rule.load(Ordering::Relaxed));
        let mut eyes = scene.open(ignores, 100);
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a"]);
        let news = News { are_rules_new: true, ..News::default() };
        is_build_ignored.store(false, Ordering::Relaxed);
        assert_eq!(eyes.look(&news), there(Changes::WORKING_TREE, &Reach::Whole));
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a", "build", "build/deep"]);
        is_build_ignored.store(true, Ordering::Relaxed);
        eyes.look(&news);
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a"]);
    }

    #[test]
    fn when_none_are_left_the_others_get_them_back() {
        let scene = Scene::new(&["a/b", "c"]);
        let mut eyes = scene.open(nothing_ignored(), 100);
        assert_eq!(eyes.give_back(Why::SystemLimit), Ok((Changes::ALL, Reach::Partly(Why::SystemLimit))));
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs"]);
        eyes.reach = Reach::Partly(Why::SystemLimit);
        let limited = there(Changes::WORKING_TREE, &Reach::Partly(Why::SystemLimit));
        assert_eq!(eyes.look(&News { are_rules_new: true, ..News::default() }), limited, "and they are not taken again");
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs"]);
        eyes.ask_again = Some(Instant::now());
        assert_eq!(eyes.look(&News::default()), there(Changes::ALL, &Reach::Whole), "but asked for after a while");
        assert_eq!(watched(&scene, &eyes), ["", ".git", ".git/refs", "a", "a/b", "c"]);
    }

    #[test]
    fn whoever_does_not_listen_any_more_stops_the_walk() {
        let scene = Scene::new(&["a/b", "c"]);
        scene.shared.end();
        assert_eq!(watched(&scene, &scene.open(nothing_ignored(), 100)), ["", ".git"]);
    }
}
