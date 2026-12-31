//! Keeps the system's watcher pointed at the right folders. Everything here looks at the disk and waits for the watcher's thread, so it runs where
//! waiting is allowed.

use std::{
    collections::BTreeSet,
    io,
    panic::{AssertUnwindSafe, catch_unwind},
    path::{Path, PathBuf},
    sync::Arc,
    time::{Duration, Instant},
};

use notify::{Config, ErrorKind, EventKindMask, PathOp, RecommendedWatcher, RecursiveMode, WatchPathConfig, Watcher as _};

use crate::{
    ears::{Ears, is_ignored},
    event::{Changes, Reach, Why},
    folders::{self, Inside},
    place::{Layout, Side},
    shared::{News, Shared},
    system,
    watch::Ignores,
};

/// So many folders are given to the watcher at once, so that it hears of changes in between.
const AT_ONCE: usize = 256;
/// A watcher that fails twice within this time is given up: it would only fail again.
const FAILS_AGAIN: Duration = Duration::from_secs(60);
/// What the system refused is asked for again after this long: another program may have given watches back.
const ASK_AGAIN: Duration = Duration::from_secs(300);

pub(crate) struct Eyes {
    layout: Arc<Layout>,
    shared: Arc<Shared>,
    ignores: Ignores,
    watcher: Option<RecommendedWatcher>,
    /// The folders with a watch of their own; the system's own way of whole trees needs no list.
    watched: BTreeSet<PathBuf>,
    room: Room,
    /// How many there may be if the system does not refuse.
    usual: Room,
    /// Why there are not more, once the system said no.
    refused: Option<Why>,
    /// When the system is asked again after it said no.
    ask_again: Option<Instant>,
    is_remote: bool,
    failed: Option<Instant>,
    reach: Reach,
}

/// How many folders may be watched. The repository's own folders always are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Room {
    all: usize,
    /// So many of them in the Git folders: thousands of refs must not leave the working tree without any.
    git: usize,
}

/// What came of giving folders a watch.
struct Spread {
    /// What the folders that are watched only now mean.
    changes: Changes,
    is_whole: bool,
}

/// What came of news.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Looked {
    /// The repository is not there any more.
    Gone,
    /// It is, and this is to be told.
    There { changes: Changes, reach: Reach },
}

impl Eyes {
    /// Looks at everything. `layout` has the real paths.
    pub(crate) fn open(layout: Layout, shared: Arc<Shared>, ignores: Ignores, most: Option<usize>) -> Self {
        let all = most.unwrap_or_else(system::most_folders);
        let room = Room { all, git: if layout.worktree.is_some() { all.div_ceil(2) } else { all } };
        let mut eyes = Self {
            is_remote: layout.roots().into_iter().any(system::is_remote),
            layout: Arc::new(layout),
            shared,
            ignores,
            watcher: None,
            watched: BTreeSet::new(),
            room,
            usual: room,
            refused: None,
            ask_again: None,
            failed: None,
            reach: Reach::Whole,
        };
        eyes.start();
        eyes
    }

    pub(crate) fn reach(&self) -> &Reach {
        &self.reach
    }

    /// Whether one of the folders is gone. A drive that does not answer now is not.
    pub(crate) fn is_gone(&self) -> bool {
        self.layout
            .roots()
            .into_iter()
            .any(|root| root.metadata().is_err_and(|error| matches!(error.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory)))
    }

    /// Follows what the news say of folders, and gives what is to be told of it.
    pub(crate) fn look(&mut self, news: &News) -> Looked {
        if self.is_gone() {
            self.watcher = None;
            return Looked::Gone;
        }
        let mut changes = news.changes;
        if news.are_rules_new {
            // What was ignored until now was not told.
            changes |= Changes::WORKING_TREE;
        }
        if let Some(reason) = &news.failure {
            changes = Changes::ALL;
            self.fail(reason);
        } else if news.is_incomplete || news.is_root_touched {
            // Nobody knows what was missed, or it is another folder of the same name.
            changes = Changes::ALL;
            if self.watcher.is_some() {
                self.start();
            }
        } else if self.watcher.is_some() {
            changes |= self.follow(news);
        }
        if self.ask_again.is_some_and(|time| time <= Instant::now()) {
            changes |= self.ask();
        }
        // It may have gone meanwhile, and then nobody watches the place where it was.
        if self.is_gone() {
            self.watcher = None;
            return Looked::Gone;
        }
        Looked::There { changes, reach: self.reach.clone() }
    }

    /// Does `look`. If it panics nothing is watched any more: nobody knows what it left undone.
    pub(crate) fn safely(&mut self, look: impl FnOnce(&mut Self) -> Looked) -> Looked {
        catch_unwind(AssertUnwindSafe(|| look(self))).unwrap_or_else(|_| {
            tracing::error!("looking after the watched folders failed");
            self.stop(Why::System("looking after the watched folders failed".to_owned()));
            Looked::There { changes: Changes::ALL, reach: self.reach.clone() }
        })
    }

    /// Asks the system once more for what it refused.
    fn ask(&mut self) -> Changes {
        let before = self.reach.clone();
        self.ask_again = None;
        self.refused = None;
        self.room = self.usual;
        if self.watcher.is_none() {
            self.start();
        } else if !system::WHOLE_TREES {
            let result = self.watch_folders();
            self.take(result);
        }
        // While it was not watched anything may have changed.
        if self.reach == before { Changes::NONE } else { Changes::ALL }
    }

    fn fail(&mut self, reason: &str) {
        tracing::warn!("the system's watcher failed");
        tracing::debug!(reason, "the reason");
        let now = Instant::now();
        if self.failed.replace(now).is_some_and(|before| now.duration_since(before) < FAILS_AGAIN) {
            self.stop(Why::System(reason.to_owned()));
        } else if self.watcher.is_some() {
            self.start();
        }
    }

    /// Begins anew with a new watcher.
    fn start(&mut self) {
        self.watcher = None;
        self.watched.clear();
        let ears = Ears::new(Arc::clone(&self.layout), Arc::clone(&self.shared), Arc::clone(&self.ignores));
        // Links are not followed: a repository's content could lead anywhere with them.
        let config = Config::default().with_event_kinds(EventKindMask::CORE).with_follow_symlinks(false);
        let result = match <RecommendedWatcher as notify::Watcher>::new(ears, config) {
            Ok(watcher) => {
                self.watcher = Some(watcher);
                if system::WHOLE_TREES { self.watch_trees() } else { self.watch_folders() }
            }
            Err(error) => Err(why(error)),
        };
        self.take(result);
    }

    /// Without a watcher there is only the time to look.
    fn stop(&mut self, why: Why) {
        self.watcher = None;
        self.watched.clear();
        self.ask_again = Some(Instant::now() + ASK_AGAIN);
        self.reach = Reach::Nothing(why);
    }

    fn take(&mut self, result: Result<(Changes, Reach), Why>) -> Changes {
        match result {
            Ok((changes, reach)) => {
                self.reach = reach;
                changes
            }
            Err(why) => {
                self.stop(why);
                Changes::ALL
            }
        }
    }

    fn watch_trees(&mut self) -> Result<(Changes, Reach), Why> {
        if let Some(watcher) = &mut self.watcher {
            for root in self.layout.outer_roots() {
                watcher.watch(root, RecursiveMode::Recursive).map_err(why)?;
            }
        }
        Ok((Changes::NONE, self.reach_if(true)))
    }

    fn reach_if(&self, is_whole: bool) -> Reach {
        if !is_whole {
            Reach::Partly(self.refused.clone().unwrap_or(Why::TooManyFolders))
        } else if self.is_remote {
            Reach::Partly(Why::Network)
        } else {
            Reach::Whole
        }
    }

    /// Gives every folder that matters a watch and takes it from every other. Fails if not even the Git folders can have one.
    fn watch_folders(&mut self) -> Result<(Changes, Reach), Why> {
        let mut seen = BTreeSet::new();
        let git = match self.watch_git(&mut seen) {
            Ok(git) => git,
            Err(why) => return self.give_back(why),
        };
        let tree: Vec<_> = self.layout.worktree.clone().into_iter().collect();
        let room = self.room.all.saturating_sub(seen.len());
        let tree = match self.spread(tree, room, Some(&mut seen)) {
            Ok(tree) => tree,
            Err(why) => return self.give_back(why),
        };
        let extra = self.watched.difference(&seen).cloned().collect();
        self.unwatch(extra);
        Ok((git.changes | tree.changes, self.reach_if(git.is_whole && tree.is_whole)))
    }

    /// Watches the repository's own folders and what matters in the Git folders. `seen` gets all of them.
    fn watch_git(&mut self, seen: &mut BTreeSet<PathBuf>) -> Result<Spread, Why> {
        let roots: Vec<_> = self.layout.roots().into_iter().map(Path::to_owned).collect();
        if let Some(watcher) = &mut self.watcher {
            for root in &roots {
                if !self.watched.contains(root) {
                    watcher.watch(root, RecursiveMode::NonRecursive).map_err(why)?;
                    self.watched.insert(root.clone());
                }
            }
        }
        let git: Vec<_> = roots.iter().filter(|root| self.layout.is_git_folder(root)).cloned().collect();
        let room = self.room.git.saturating_sub(git.len());
        seen.extend(roots);
        self.spread(git, room, Some(seen))
    }

    /// Watches the folders below `level`, whose own are watched already, the nearest first and at most `room` of them.
    ///
    /// Each folder is watched before it is looked into. So what comes into it is either found or heard of. With `seen` all below is looked at and
    /// noted there; without, only what has no watch yet.
    fn spread(&mut self, level: Vec<PathBuf>, mut room: usize, mut seen: Option<&mut BTreeSet<PathBuf>>) -> Result<Spread, Why> {
        let mut spread = Spread { changes: Changes::NONE, is_whole: true };
        let mut level: Vec<_> = level.into_iter().map(|folder| (folder, false)).collect();
        while !level.is_empty() && !self.shared.is_over() {
            let mut below = BTreeSet::new();
            for (folder, is_new) in &level {
                let inside = self.inside(folder);
                if *is_new {
                    spread.changes |= inside.changes;
                }
                below.extend(inside.folders);
            }
            match &seen {
                Some(seen) => below.retain(|folder| !seen.contains(folder)),
                None => below.retain(|folder| !self.watched.contains(folder)),
            }
            spread.is_whole &= below.len() <= room;
            level = below.into_iter().take(room).map(|folder| (folder.clone(), !self.watched.contains(&folder))).collect();
            self.watch(level.iter().filter(|(_, is_new)| *is_new).map(|(folder, _)| folder.clone()).collect())?;
            level.retain(|(folder, _)| self.watched.contains(folder));
            room -= level.len();
            if let Some(seen) = &mut seen {
                seen.extend(level.iter().map(|(folder, _)| folder.clone()));
            }
        }
        Ok(spread)
    }

    /// The user has no watches left: those of the working tree go back, so that other programs work again. Its root keeps its own. Fails if even
    /// then the Git folders can't have theirs.
    fn give_back(&mut self, why: Why) -> Result<(Changes, Reach), Why> {
        let is_extra = |folder: &Path| self.layout.inner(folder).is_some_and(|inner| !inner.as_os_str().is_empty());
        let extra = self.watched.iter().filter(|folder| is_extra(folder)).cloned().collect();
        self.unwatch(extra);
        let mut seen = BTreeSet::new();
        self.watch_git(&mut seen)?;
        self.room = Room { all: seen.len(), git: seen.iter().filter(|folder| self.is_of_git(folder)).count() };
        self.refused = Some(why.clone());
        self.ask_again = Some(Instant::now() + ASK_AGAIN);
        Ok((Changes::ALL, Reach::Partly(why)))
    }

    fn is_of_git(&self, folder: &Path) -> bool {
        self.layout.side(folder).is_some_and(|(side, _)| side != Side::Tree)
    }

    fn inside(&self, folder: &Path) -> Inside {
        folders::inside(folder, &self.layout, |path| self.is_ignored(path))
    }

    fn is_ignored(&self, folder: &Path) -> bool {
        self.layout.inner(folder).is_some_and(|inner| is_ignored(&self.ignores, inner, true))
    }

    /// Watches folders that came and forgets those that went. Gives what the new ones mean.
    fn follow(&mut self, news: &News) -> Changes {
        if system::WHOLE_TREES {
            let brings =
                |folder: &PathBuf| folders::brings_rules(folder, &self.layout, |path| self.is_ignored(path), || self.shared.is_over());
            return if news.new_folders.iter().any(brings) { Changes::IGNORE_RULES } else { Changes::NONE };
        }
        let before = self.watched.len();
        // A new folder can have taken the place of another one, whose watch went with it.
        for path in news.gone.iter().chain(&news.new_folders) {
            let below: Vec<_> = self.watched.range(path.clone()..).take_while(|folder| folder.starts_with(path)).cloned().collect();
            if below.iter().any(|folder| self.layout.roots().contains(&&**folder)) {
                self.start();
                return Changes::ALL;
            }
            self.unwatch(below);
        }
        let has_new_room = self.watched.len() < before && matches!(self.reach, Reach::Partly(Why::TooManyFolders | Why::SystemLimit));
        if news.are_rules_new || has_new_room {
            let result = self.watch_folders();
            return self.take(result);
        }
        let result = self.watch_new(&news.new_folders).or_else(|why| self.give_back(why));
        self.take(result)
    }

    /// Looks again into the folders that got new ones.
    fn watch_new(&mut self, new: &[PathBuf]) -> Result<(Changes, Reach), Why> {
        let around: BTreeSet<_> = new.iter().filter_map(|folder| folder.parent()).filter(|folder| self.watched.contains(*folder)).collect();
        let (git, tree): (Vec<_>, Vec<_>) = around.into_iter().map(Path::to_owned).partition(|folder| self.is_of_git(folder));
        let mut spread = Spread { changes: Changes::NONE, is_whole: true };
        if !git.is_empty() {
            let used = self.watched.iter().filter(|folder| self.is_of_git(folder)).count();
            let room = self.room.git.saturating_sub(used).min(self.room.all.saturating_sub(self.watched.len()));
            spread = self.spread(git, room, None)?;
        }
        let of_tree = self.spread(tree, self.room.all.saturating_sub(self.watched.len()), None)?;
        let is_whole = spread.is_whole && of_tree.is_whole;
        let reach = if is_whole { self.reach.clone() } else { self.reach_if(false) };
        Ok((spread.changes | of_tree.changes, reach))
    }

    /// Gives each of `folders` a watch. One that is gone or closed to the user is left out: `git` can't read it either.
    fn watch(&mut self, mut folders: Vec<PathBuf>) -> Result<(), Why> {
        let Some(watcher) = &mut self.watcher else { return Ok(()) };
        folders.retain(|folder| !self.watched.contains(folder));
        for some in folders.chunks(AT_ONCE) {
            let alone = || WatchPathConfig::new(RecursiveMode::NonRecursive).with_dereference_symlinks(false);
            let mut left: Vec<_> = some.iter().map(|folder| PathOp::Watch(folder.clone(), alone())).collect();
            self.watched.extend(some.iter().cloned());
            while let Err(error) = watcher.update_paths(std::mem::take(&mut left)) {
                if let Some(origin) = &error.origin {
                    self.watched.remove(origin.as_path());
                }
                left = error.remaining;
                if let Some(why) = refusal(error.source) {
                    for op in left {
                        self.watched.remove(op.as_path());
                    }
                    return Err(why);
                }
            }
        }
        Ok(())
    }

    fn unwatch(&mut self, folders: Vec<PathBuf>) {
        for folder in folders {
            if let Some(watcher) = &mut self.watcher {
                // The system may have taken it away with the folder.
                let _ = watcher.unwatch(&folder);
            }
            self.watched.remove(&folder);
        }
    }

    #[cfg(all(test, target_os = "linux"))]
    pub(crate) fn watched(&self) -> &BTreeSet<PathBuf> {
        &self.watched
    }
}

/// Why no more folders can be watched. None: it was only this one.
fn refusal(error: notify::Error) -> Option<Why> {
    match &error.kind {
        ErrorKind::PathNotFound => None,
        ErrorKind::Io(io)
            if matches!(io.kind(), io::ErrorKind::NotFound | io::ErrorKind::NotADirectory | io::ErrorKind::PermissionDenied) =>
        {
            None
        }
        _ => Some(why(error)),
    }
}

fn why(error: notify::Error) -> Why {
    match error.kind {
        ErrorKind::MaxFilesWatch => Why::SystemLimit,
        ErrorKind::Io(io) if system::is_limit(&io) => Why::SystemLimit,
        kind => Why::System(notify::Error::new(kind).to_string()),
    }
}

#[cfg(test)]
#[path = "eyes_tests.rs"]
mod tests;
