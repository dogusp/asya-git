//! What a repository is asked. Everything here only reads, or changes what is chosen and typed.

use std::{
    collections::HashSet,
    path::{Path, PathBuf},
    sync::Arc,
};

use asya_for_git_diff::{Limits, WholeFile};
use asya_for_git_git::{
    Ahead, Compared, ConfigKey, Content, DiffOptions, FileChange, Identity, KeptFile, KeptWork, Leaving, LockFile, Repository, Setting,
    Undo, Wanted, in_folder,
};
use asya_for_git_model::{
    BranchName, Commit, DiffContent, Failure, FailureKind, ObjectId, RefName, Remote, RemoteName, RepoPath, Revision, Rules,
    SignatureState, Stash, Status, Tag, TagName, Worktree,
};
use asya_for_git_store::Draft;

use crate::{
    Changes, Event, Part, Repo,
    branches::{self, BranchList, Branches},
    changes::ChangeFilter,
    diff_view::{DiffLook, DiffView},
    lock,
};

/// So many commits are in one list. Their ids take 4 MB.
const HISTORY: usize = 100_000;
/// A picture has at most so many bytes.
const PICTURE: usize = 32 * 1024 * 1024;
/// A file has at most so many bytes to be shown between the hunks of its diff.
const WHOLE: usize = 8 * 1024 * 1024;
/// So many commits are looked at before a forced push.
const REPLACED: usize = 1000;

/// How a diff is wanted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiffWish {
    /// How it is drawn.
    pub look: DiffLook,
    /// Without changes of nothing but whitespace. No lines can be chosen then.
    pub hide_whitespace: bool,
    /// Also a large one: "Show anyway".
    pub anyway: bool,
}

/// Which commits a list has.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum HistoryOf {
    /// Those of what is checked out.
    Here,
    /// Those of a branch or commit.
    Of(Revision),
    /// "Behind": those the other has and what is checked out does not.
    Behind(Revision),
    /// "Ahead": those that only what is checked out has.
    Ahead(Revision),
}

/// A list of commits. Its rows are asked for by window: [`Repo::commits`].
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct History {
    ids: Arc<[ObjectId]>,
    not_pushed: Arc<HashSet<ObjectId>>,
}

/// A row of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommitRow {
    /// The commit.
    pub commit: Commit,
    /// There is a remote, and it does not have it as far as is known here: it has the arrow, and may be rewritten without a question. Without any remote it is false for
    /// all of them, for then an arrow says nothing; [`Repo::last_commit`] tells these apart.
    pub is_not_pushed: bool,
}

/// Whether others can have a commit, as far as is known here.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Pushed {
    /// A branch of a remote has it. Undone or changed, the branch has to be force pushed.
    Yes,
    /// No branch of a remote has it.
    No,
    /// There is no remote.
    NoRemote,
}

/// The newest commit of what is checked out.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LastCommit {
    /// The commit.
    pub commit: Commit,
    /// Whether it is at a remote.
    pub pushed: Pushed,
}

impl History {
    /// How many rows there are.
    #[must_use]
    pub fn count(&self) -> usize {
        self.ids.len()
    }

    /// There are more, older ones, which are not listed.
    #[must_use]
    pub fn is_cut_off(&self) -> bool {
        self.ids.len() == HISTORY
    }

    /// The commit of a row.
    #[must_use]
    pub fn id(&self, row: usize) -> Option<&ObjectId> {
        self.ids.get(row)
    }

    /// The row of a commit.
    #[must_use]
    pub fn row_of(&self, commit: &ObjectId) -> Option<usize> {
        self.ids.iter().position(|id| id == commit)
    }
}

/// What a forced push would replace.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Replaced {
    /// The branch that is checked out, for the same command.
    pub branch: BranchName,
    /// Where the branch at the remote stands, as far as is known: for [`Command::ForcePush`](crate::Command::ForcePush).
    pub seen: ObjectId,
    /// The commits that are only there, the newest first: how many, and by whom.
    pub commits: Vec<Commit>,
    /// What the branch is called at the remote.
    pub there: BranchName,
    /// What its service asks of those who push to it. None if nobody knows: without a sign-in, or if it did not answer soon.
    pub rules: Option<Rules>,
}

/// Both sides of a picture, as bytes. Whoever draws them decodes them with limits.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Pictures {
    /// Before.
    pub old: Option<Vec<u8>>,
    /// After.
    pub new: Option<Vec<u8>>,
}

impl Repo {
    /// What has changed, what is checked out and what waits, as the window shows it. None until it was read.
    #[must_use]
    pub fn status(&self) -> Option<Arc<Status>> {
        lock(&self.0.now).status.clone()
    }

    /// The remotes, as they were read last.
    #[must_use]
    pub fn remotes(&self) -> Vec<Remote> {
        lock(&self.0.now).remotes.clone()
    }

    /// The list of changed files.
    #[must_use]
    pub fn changes(&self, filter: &ChangeFilter) -> Option<Changes> {
        let (status, selection) = {
            let now = lock(&self.0.now);
            (now.status.clone()?, Arc::clone(&now.selection))
        };
        Some(Changes::new(status, selection, filter))
    }

    /// The same list, filtered beside the thread that draws: for a text that is typed, as there can be a hundred thousand files.
    ///
    /// # Errors
    /// Only if the app ends.
    pub async fn filtered_changes(&self, filter: ChangeFilter) -> Result<Option<Changes>, Failure> {
        let repo = self.clone();
        tokio::task::spawn_blocking(move || repo.changes(&filter)).await.map_err(|error| crate::app::fell(&error))
    }

    fn change_selection(&self, change: impl FnOnce(&mut crate::selection::Selection, &Status)) {
        {
            let mut now = lock(&self.0.now);
            let Some(status) = now.status.clone() else { return };
            change(Arc::make_mut(&mut now.selection), &status);
            self.remember_selection(&now);
        }
        self.tell(Event::Changed(self.0.id, Part::Status));
    }

    /// Chooses files for the next commit, or takes them out.
    pub fn choose(&self, files: &[RepoPath], is_chosen: bool) {
        self.change_selection(|selection, _| files.iter().for_each(|file| selection.set(file, is_chosen)));
    }

    /// Chooses all files or none; what appears later goes the same way.
    pub fn choose_all(&self, is_chosen: bool) {
        self.change_selection(|selection, status| selection.set_all(status, is_chosen));
    }

    /// Chooses lines of a hunk or takes them out; [`DiffView::lines_of`] gives those of all of it.
    pub fn choose_lines(&self, view: &DiffView, hunk: usize, lines: &[usize], is_chosen: bool) {
        self.change_selection(|selection, _| selection.set_lines(view.diff(), hunk, lines, is_chosen));
    }

    /// The chosen lines of a diff, for each hunk their places in order.
    #[must_use]
    pub fn chosen_lines(&self, view: &DiffView) -> Vec<Vec<usize>> {
        let selection = Arc::clone(&lock(&self.0.now).selection);
        selection.chosen(view.diff())
    }

    /// The diff of a file: mostly one; two for a file that became something else; none if nothing differs, as when whitespace is hidden.
    ///
    /// # Errors
    /// What `git` says; `ContentMissing` in a partial clone.
    pub async fn diff(&self, compared: &Compared, file: &Wanted, wish: DiffWish) -> Result<Vec<DiffView>, Failure> {
        let usual = Limits::default();
        let limits = if wish.anyway { Limits { bytes_large: usual.bytes_max, ..usual } } else { usual };
        let options = &DiffOptions { limits, hide_whitespace: wish.hide_whitespace };
        let diffs = self.read(|repository| async move { repository.diff(compared, file, options).await }).await?;
        let diffs: Vec<_> = diffs.into_iter().map(Arc::new).collect();
        let is_text = matches!(diffs.as_slice(), [one] if matches!(one.file().content, DiffContent::Text { .. }));
        let whole = if is_text {
            match self.read(|repository| async move { repository.new_side(compared, file, WHOLE).await }).await {
                Ok(Some(Content::Bytes(bytes))) => Some(Arc::new(WholeFile::new(bytes))),
                // Then nothing can be expanded, which is no reason not to show the diff.
                _ => None,
            }
        } else {
            None
        };
        if *compared == Compared::WorkingTree
            && let [one] = diffs.as_slice()
            && one.lines_can_be_chosen()
        {
            let mut now = lock(&self.0.now);
            Arc::make_mut(&mut now.selection).follow_diff(&file.path, Some(one));
            self.remember_selection(&now);
        }
        let made = tokio::task::spawn_blocking(move || {
            diffs.into_iter().map(|diff| DiffView::new(diff, whole.clone(), wish.look)).collect::<Vec<_>>()
        });
        made.await.map_err(|error| crate::app::fell(&error))
    }

    /// The bytes of a picture before and after.
    ///
    /// # Errors
    /// What `git` says. A side that is too large is left out.
    pub async fn pictures(&self, compared: &Compared, file: &Wanted) -> Result<Pictures, Failure> {
        let bytes = |content: Option<Content>| match content {
            Some(Content::Bytes(bytes)) => Some(bytes),
            _ => None,
        };
        let new = self.read(|repository| async move { repository.new_side(compared, file, PICTURE).await }).await?;
        let files = self.read(|repository| async move { repository.files(compared).await }).await?;
        let old = match files.into_iter().find(|change| change.path == file.path).and_then(|change| change.old) {
            Some(id) => {
                let id = &id;
                self.read(|repository| async move { repository.blob(id, PICTURE).await }).await?
            }
            None => None,
        };
        Ok(Pictures { old: bytes(old), new: bytes(new) })
    }

    /// The files of a commit, of several, of a branch or of a stash.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn files(&self, compared: &Compared) -> Result<Vec<FileChange>, Failure> {
        self.read(|repository| async move { repository.files(compared).await }).await
    }

    /// The message that is being written for this worktree.
    #[must_use]
    pub fn draft(&self) -> Option<Draft> {
        self.0.core.parts.store.state().repository(self.0.id)?.draft(&self.folder()).cloned()
    }

    /// Those of these files that are repositories of their own, or folders with one in them, for the question before they are discarded: it has to name them as such. Without
    /// a trash they stay, and [`Done::notes`](crate::Done::notes) says so.
    ///
    /// # Errors
    /// If a folder can't be read.
    pub async fn repositories_among(&self, files: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
        self.read(|repository| async move { repository.repositories_among(files).await }).await
    }

    /// Those of these files that Git LFS keeps when they are committed, so that their size stands in nobody's way.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn kept_in_lfs(&self, files: &[RepoPath]) -> Result<Vec<RepoPath>, Failure> {
        self.read(|repository| async move { repository.kept_in_lfs(files).await }).await
    }

    /// Keeps what is typed, over a restart too. An empty one is forgotten.
    pub fn keep_draft(&self, draft: Draft) {
        let folder = self.folder();
        self.0.core.change_saved(self.0.id, |saved| saved.keep_draft(&folder, draft));
    }

    /// A list of commits. It is taken anew after [`Part::Refs`].
    ///
    /// # Errors
    /// `NotFound` for what is not there; what `git` says.
    pub async fn history(&self, of: &HistoryOf) -> Result<History, Failure> {
        let range = |from: &Revision, to: &Revision| Revision::Range(Box::new(from.clone()), Box::new(to.clone()));
        let from = &match of {
            HistoryOf::Here => Revision::Head,
            HistoryOf::Of(revision) => revision.clone(),
            HistoryOf::Behind(other) => range(&Revision::Head, other),
            HistoryOf::Ahead(other) => range(other, &Revision::Head),
        };
        let ids = self.read(|repository| async move { repository.history(from, HISTORY).await }).await?;
        // A remote that nothing was pushed to yet and nothing fetched from has none of them.
        let not_pushed = if !ids.is_empty() && !self.remotes().is_empty() {
            self.read(|repository| async move { repository.on_no_remote(from, HISTORY).await }).await?
        } else {
            Vec::new()
        };
        Ok(History { ids: ids.into(), not_pushed: Arc::new(not_pushed.into_iter().collect()) })
    }

    /// The newest commit, for the box: to be undone or changed. None before the first one. Only this one is read, so it can be asked after every [`Part::Refs`] and
    /// [`Part::Settings`].
    ///
    /// # Errors
    /// What `git` says.
    pub async fn last_commit(&self) -> Result<Option<LastCommit>, Failure> {
        let has_remote = !self.remotes().is_empty();
        self.read(|repository| async move {
            let Some(commit) = repository.log(&Revision::Head, 0, 1).await?.pop() else { return Ok(None) };
            let pushed = if !has_remote {
                Pushed::NoRemote
            } else if repository.on_no_remote(&commit.id.clone().into(), 1).await?.is_empty() {
                Pushed::Yes
            } else {
                Pushed::No
            };
            Ok(Some(LastCommit { commit, pushed }))
        })
        .await
    }

    /// The rows of a list from one on, as many as there are up to `count`.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn commits(&self, history: &History, from: usize, count: usize) -> Result<Vec<CommitRow>, Failure> {
        let end = from.saturating_add(count).min(history.ids.len());
        let Some(ids) = history.ids.get(from..end).filter(|ids| !ids.is_empty()) else { return Ok(Vec::new()) };
        let commits = self.read(|repository| async move { repository.commits(ids).await }).await?;
        let row = |commit: Commit| CommitRow { is_not_pushed: history.not_pushed.contains(&commit.id), commit };
        Ok(commits.into_iter().map(row).collect())
    }

    /// What `git` says about the signature of a commit. It starts the user's own program for signatures.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn signature(&self, commit: &ObjectId) -> Result<SignatureState, Failure> {
        self.read(|repository| async move { repository.signature(commit).await }).await
    }

    /// The branches with `text` in their names. While the user types, [`Repo::all_branches`] is asked once and [`Branches::matching`] for each letter.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn branches(&self, text: &str) -> Result<BranchList, Failure> {
        Ok(self.all_branches().await?.matching(text))
    }

    /// All branches, to be filtered without asking again. They are taken anew after [`Part::Refs`].
    ///
    /// # Errors
    /// What `git` says.
    pub async fn all_branches(&self) -> Result<Branches, Failure> {
        let look = self.next_look();
        let refs = self.read(|repository| async move { repository.refs().await }).await?;
        let stashes = self.stashes().await?;
        let Some(status) = self.status() else { return Ok(Branches::default()) };
        let branches = {
            let state = self.0.core.parts.store.state();
            let recent = state.repository(self.0.id).map(asya_for_git_store::SavedRepository::recent_branches).unwrap_or_default();
            let names: Vec<_> = self.remotes().into_iter().map(|remote| remote.name).collect();
            let default = branches::default_of(&refs, self.remote().as_ref().map(|remote| &remote.name));
            Branches::new(&refs, &status.head, &names, default, recent, &stashes)
        };
        self.keep_branches(look, &branches);
        Ok(branches)
    }

    /// The branches as they were read last, for a list that opens at once. None until they were read.
    #[must_use]
    pub fn known_branches(&self) -> Option<Branches> {
        lock(&self.0.now).branches.clone()
    }

    /// The tags.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn tags(&self) -> Result<Vec<Tag>, Failure> {
        Ok(self.read(|repository| async move { repository.refs().await }).await?.tags)
    }

    /// The newest commit of this branch as it is now. None if there is no such branch.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn tip_of(&self, branch: &BranchName) -> Result<Option<ObjectId>, Failure> {
        self.read(|repository| async move { repository.tip_of(branch).await }).await
    }

    /// The tags whose commits are in the history of this commit. Where it was sent, sending them publishes no other commit.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn tags_in(&self, tip: &ObjectId) -> Result<Vec<TagName>, Failure> {
        self.read(|repository| async move { repository.tags_in(tip).await }).await
    }

    /// How many commits these tags or commits bring along that this remote does not have, as far as was last fetched.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn count_beyond(&self, remote: &RemoteName, from: &[ObjectId]) -> Result<usize, Failure> {
        self.read(|repository| async move { repository.count_beyond(remote, from).await }).await
    }

    /// All stashes, the newest first. Those that were made elsewhere have no files with them.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn stashes(&self) -> Result<Vec<Stash>, Failure> {
        self.read(|repository| async move { repository.stashes().await }).await
    }

    /// The files that keep a stash from coming back: they have changes here.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn stash_in_the_way(&self, stash: &ObjectId) -> Result<Vec<RepoPath>, Failure> {
        self.read(|repository| async move { repository.stash_in_the_way(stash).await }).await
    }

    /// The worktrees, the main one first.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn worktrees(&self) -> Result<Vec<Worktree>, Failure> {
        self.read(|repository| async move { repository.worktrees().await }).await
    }

    /// What would go with a worktree, for the dialog that deletes it.
    ///
    /// # Errors
    /// `NotTrusted` if it has to be opened by itself first.
    pub async fn leaving(&self, folder: &Path) -> Result<Leaving, Failure> {
        // Not through `read`: what is not trusted here is the other worktree, and opening this one again would not help.
        self.engine().repository.leaving(folder).await
    }

    /// What can be taken back, the newest first.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn undos(&self) -> Result<Vec<Undo>, Failure> {
        self.read(|repository| async move { repository.undos().await }).await
    }

    /// What is kept under the number of an [`Undo`]: the commits that are nowhere else, and the files as they were.
    ///
    /// # Errors
    /// What `git` says; `ChangedMeanwhile` if nothing is kept under it any more.
    pub async fn kept(&self, number: u64) -> Result<KeptWork, Failure> {
        self.read(|repository| async move { repository.kept(number).await }).await
    }

    /// Saves one of these files to a place where nothing is, whatever its size. It is no [`Command`](crate::Command): nothing of the repository changes, and no
    /// command is waited for. Dropping the future stops it, and then nothing of the file is left.
    ///
    /// # Errors
    /// `Exists` if anything is at `to`; `LargeFileMissing` if the content of a large file (Git LFS) is not here; `ContentMissing` in a partial clone;
    /// `ChangedMeanwhile` if nothing is kept under this number any more; `Unknown` with the reason for a submodule, and for a link on Windows.
    pub async fn save_kept(&self, number: u64, file: &KeptFile, to: &Path) -> Result<(), Failure> {
        self.once(|repository| async move { repository.save_kept(number, file, to).await }).await
    }

    /// What a merge of this would do: for the dialogs, the comparison, and a preview of a pull request.
    ///
    /// # Errors
    /// `NotFound` if it is not there.
    pub async fn look_ahead(&self, other: &Revision) -> Result<Ahead, Failure> {
        self.read(|repository| async move { repository.look_ahead(other).await }).await
    }

    /// What a forced push would replace, for its question.
    ///
    /// # Errors
    /// `NotFound` if the branch follows nothing.
    pub async fn force_push(&self) -> Result<Replaced, Failure> {
        let missing = || Failure::new(FailureKind::NotFound);
        let status = self.status().ok_or_else(missing)?;
        let branch = status.head.branch().cloned().ok_or_else(missing)?;
        let upstream = status.upstream.clone().filter(|upstream| upstream.exists).ok_or_else(missing)?;
        let there: RefName = upstream.branch.to_ref_at(&upstream.remote);
        let refs = self.read(|repository| async move { repository.refs().await }).await?;
        let seen = refs.branches.into_iter().find(|branch| branch.reference == there).map(|branch| branch.tip).ok_or_else(missing)?;
        let only_there = &Revision::Range(Box::new(Revision::Head), Box::new(Revision::Object(seen.clone())));
        let commits = self.read(|repository| async move { repository.log(only_there, 0, REPLACED).await }).await?;
        // Known before the question, as a refusal after it would be a surprise.
        let rules = self.rules_soon().await;
        Ok(Replaced { branch, seen, commits, there: upstream.branch, rules })
    }

    /// Name and address of the next commit, and where they stand.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn identity(&self) -> Result<Identity, Failure> {
        self.read(|repository| async move { repository.identity().await }).await
    }

    /// A setting of Git that counts here.
    ///
    /// # Errors
    /// What `git` says.
    pub async fn setting(&self, key: &ConfigKey) -> Result<Option<Setting>, Failure> {
        self.read(|repository| async move { repository.setting(key).await }).await
    }

    /// A lock that a failure named (`Locked`), with its age, for the question whether to remove it. None if it is gone.
    ///
    /// # Errors
    /// Only if the app ends.
    pub async fn lock(&self, path: PathBuf) -> Result<Option<LockFile>, Failure> {
        let repository: Repository = self.engine().repository;
        let look = tokio::task::spawn_blocking(move || repository.look_at_lock(&path));
        look.await.map_err(|error| crate::app::fell(&error))
    }

    /// The whole path of a file, for the editor, the file manager or the trash. None if this system would find something else than a file of the repository there:
    /// the list comes from a stranger, and nothing outside is ever opened or deleted for it.
    #[must_use]
    pub fn path_of(&self, file: &RepoPath) -> Option<PathBuf> {
        in_folder(&self.folder(), file)
    }
}
