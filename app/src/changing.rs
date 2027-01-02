//! The list of changed files (docs/DESIGN.md §3, "Changes"): which rows are selected, what is said of them, and what is done with them. What goes into
//! the commit is the core's; what is selected is only looked at, and what the menu is about.

use std::{
    collections::{HashMap, HashSet},
    ops::Deref,
    path::PathBuf,
};

use asya_for_git_core::{ChangeRow, Command, DiffView, Ignored, Repo, Tick};
use asya_for_git_model::{ChangeKind, DiffContent, LineKind, RepoPath, is_hidden};

use crate::{
    commands::{CommandId, Handler, Table},
    desk,
    doing::{self, files},
    notices, open,
    questions::{self, Question},
    rows, shown,
    system::TRASH,
};

/// What stands over the reason.
pub(crate) const NOT_OPENED: &str = "The file could not be opened.";
const NOT_SHOWN: &str = "The file could not be shown.";

/// So many letters of a line are enough to know it again.
const LINE_SAID: usize = 120;

/// The files of the list in their order, as they are shown. There can be a hundred thousand, so this is made beside Qt's thread, and a row is only
/// looked up when it is drawn.
#[derive(Debug, Clone, Default)]
pub(crate) struct Listed {
    paths: Vec<RepoPath>,
    places: HashMap<RepoPath, usize>,
}

impl Listed {
    pub(crate) fn new(paths: Vec<RepoPath>) -> Self {
        let places = paths.iter().cloned().zip(0..).collect();
        Self { paths, places }
    }

    pub(crate) fn place_of(&self, path: &RepoPath) -> Option<usize> {
        self.places.get(path).copied()
    }
}

impl Deref for Listed {
    type Target = [RepoPath];

    fn deref(&self) -> &[RepoPath] {
        &self.paths
    }
}

/// How the list becomes another one, for the view: [`rows::Step`] without the rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shift {
    Remove { first: usize, last: usize },
    Insert { first: usize, last: usize },
    Move { from: usize, to: usize },
    Replace(usize),
}

impl Shift {
    /// How many rows there are afterwards.
    pub(crate) const fn count(self, before: usize) -> usize {
        match self {
            Self::Remove { first, last } => before - (last - first + 1),
            Self::Insert { first, last } => before + (last - first + 1),
            Self::Move { .. } => before,
            Self::Replace(count) => count,
        }
    }
}

#[derive(Clone, PartialEq)]
struct Named(RepoPath);

impl rows::Row for Named {
    type Key = RepoPath;

    fn key(&self) -> RepoPath {
        self.0.clone()
    }
}

/// What makes `new` of `old`. Not on Qt's thread.
pub(crate) fn shifts(old: &[RepoPath], new: &[RepoPath]) -> Vec<Shift> {
    if old == new {
        return Vec::new();
    }
    let named = |paths: &[RepoPath]| paths.iter().cloned().map(Named).collect::<Vec<_>>();
    let shift = |step| match step {
        rows::Step::Remove { first, last } => Some(Shift::Remove { first, last }),
        rows::Step::Insert(at, new) => Some(Shift::Insert { first: at, last: at + new.len() - 1 }),
        rows::Step::Move { from, to } => Some(Shift::Move { from, to }),
        rows::Step::Change(..) => None,
        rows::Step::Replace(new) => Some(Shift::Replace(new.len())),
    };
    rows::steps(&named(old), &named(new)).into_iter().filter_map(shift).collect()
}

/// How a row is chosen: `ListPane.Choice`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Choice {
    Only,
    Toggle,
    Range,
}

impl Choice {
    pub(crate) const fn numbered(number: i32) -> Self {
        match number {
            1 => Self::Toggle,
            2 => Self::Range,
            _ => Self::Only,
        }
    }
}

/// The selected rows.
#[derive(Debug, Clone, Default)]
pub(crate) struct Selected {
    files: HashSet<RepoPath>,
    /// Where a range begins.
    from: Option<RepoPath>,
    /// The place of the last choice, for when that row goes.
    place: usize,
}

impl Selected {
    pub(crate) fn has(&self, path: &RepoPath) -> bool {
        self.files.contains(path)
    }

    pub(crate) fn choose(&mut self, all: &Listed, row: usize, choice: Choice) {
        let Some(path) = all.get(row) else { return };
        self.place = row;
        match choice {
            Choice::Only => self.files = HashSet::from([path.clone()]),
            Choice::Toggle => {
                if !self.files.remove(path) {
                    self.files.insert(path.clone());
                }
            }
            Choice::Range => {
                let from = self.from.as_ref().and_then(|from| all.place_of(from)).unwrap_or(row);
                self.files = all[from.min(row)..=from.max(row)].iter().cloned().collect();
                return;
            }
        }
        self.from = Some(path.clone());
    }

    pub(crate) fn choose_all(&mut self, all: &Listed) {
        self.files = all.iter().cloned().collect();
    }

    /// The list is this now. What is gone is not selected any more, and if nothing is left, the row that came into its place is: after a commit or a
    /// discard the next file is looked at.
    pub(crate) fn keep(&mut self, all: &Listed) {
        self.files.retain(|path| all.place_of(path).is_some());
        if self.files.is_empty() && !all.is_empty() {
            self.choose(all, self.place.min(all.len() - 1), Choice::Only);
        }
    }

    /// The only one, whose diff is shown.
    pub(crate) fn only(&self) -> Option<&RepoPath> {
        if self.files.len() == 1 { self.files.iter().next() } else { None }
    }

    /// Where they stand, in order.
    pub(crate) fn places(&self, all: &Listed) -> Vec<usize> {
        let mut places: Vec<_> = self.files.iter().filter_map(|path| all.place_of(path)).collect();
        places.sort_unstable();
        places
    }
}

/// The files that the menu was opened for, and what it says of them. It stays about these while it is open: under it a file can become clean, and then its
/// neighbour is selected, which nobody wanted to discard.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub(crate) struct ForMenu {
    pub(crate) paths: Vec<RepoPath>,
    /// Of the first one.
    pub(crate) folder: String,
    pub(crate) ending: String,
    /// What Git knows stays known to it, whatever is ignored.
    pub(crate) can_ignore: bool,
    /// Git LFS can keep them: they are there, and files of this repository.
    pub(crate) can_keep_large: bool,
    /// How many of them go into the commit, as one box would show it.
    pub(crate) tick: Option<Tick>,
    pub(crate) can_open: bool,
}

impl ForMenu {
    pub(crate) fn new(rows: Vec<ChangeRow>) -> Self {
        let first = rows.first();
        Self {
            folder: first.and_then(|change| folder(&change.path)).map(|folder| folder.to_string()).unwrap_or_default(),
            ending: first.and_then(|change| ending(&change.path)).unwrap_or_default(),
            can_ignore: !rows.is_empty() && rows.iter().all(|change| change.is_untracked),
            can_keep_large: !rows.is_empty() && rows.iter().all(|change| can_open(change) && change.submodule.is_none()),
            tick: joint_tick(&rows),
            can_open: matches!(rows.as_slice(), [one] if can_open(one)),
            paths: rows.into_iter().map(|change| change.path).collect(),
        }
    }

    /// Git LFS keeps only files. The list does not tell links from them, the disk does.
    pub(crate) fn look_for_links(&mut self, is_link: impl Fn(&RepoPath) -> bool) {
        self.can_keep_large &= !self.paths.iter().any(is_link);
    }
}

/// What one box for all of these shows. None for none.
fn joint_tick(rows: &[ChangeRow]) -> Option<Tick> {
    let first = rows.first()?.tick;
    Some(if rows.iter().all(|change| change.tick == first) { first } else { Tick::Some })
}

pub(crate) fn can_open(change: &ChangeRow) -> bool {
    change.kind != ChangeKind::Deleted
}

/// The name that `StateMark` has for what happened to a file.
pub(crate) const fn state(change: &ChangeRow) -> &'static str {
    if change.conflict.is_some() {
        return "conflicted";
    }
    match change.kind {
        ChangeKind::Added | ChangeKind::Copied => "added",
        ChangeKind::Deleted => "deleted",
        ChangeKind::Renamed => "renamed",
        ChangeKind::Conflicted => "conflicted",
        ChangeKind::Modified | ChangeKind::TypeChanged => "modified",
    }
}

/// What a check box says of itself.
const fn tick(tick: Tick) -> &'static str {
    match tick {
        Tick::All => "included",
        Tick::Some => "partly included",
        Tick::Nothing => "not included",
    }
}

/// What a screen reader says of a row.
pub(crate) fn spoken(change: &ChangeRow) -> String {
    let mut words = vec![format!("{}{}", change.folder, change.name), state(change).to_owned()];
    words.extend(change.from.as_ref().map(|from| format!("before: {from}")));
    words.extend(submodule(change));
    words.push(tick(change.tick).to_owned());
    words.join(", ")
}

/// What differs in a submodule. Its own files can't be committed from here.
pub(crate) fn submodule(change: &ChangeRow) -> Option<String> {
    let state = change.submodule?;
    let parts = [(state.commit, "another commit"), (state.changes, "changed files"), (state.untracked, "new files")];
    let parts: Vec<_> = parts.into_iter().filter_map(|(is_so, words)| is_so.then_some(words)).collect();
    Some(format!("submodule with {}", if parts.is_empty() { "changes".to_owned() } else { parts.join(" and ") }))
}

/// The line over the list: "3 files", or with a filter "1 of 3 files".
pub(crate) fn found(shown: usize, all: usize, is_cut_off: bool) -> String {
    let count = if shown == all { files(all) } else { format!("{shown} of {}", files(all)) };
    if is_cut_off { format!("{count}. More changed than can be listed; those are in no commit.") } else { count }
}

/// The folder of a path as a path. None at the root.
pub(crate) fn folder(path: &RepoPath) -> Option<RepoPath> {
    let bytes = path.as_bytes();
    let end = bytes.iter().rposition(|byte| *byte == b'/')?;
    RepoPath::new(&bytes[..end]).ok()
}

/// What stands after the last dot of the name, as it is written: for Git `.PSD` is another ending than `.psd`. Every sign can be in it, a space and those of
/// a pattern too: the engine writes them so that they stand for themselves. None for `.gitignore`, for a name without a dot, for a sentence that goes on after
/// one, and for what can't be shown as it is.
pub(crate) fn ending(path: &RepoPath) -> Option<String> {
    let bytes = path.as_bytes();
    let name = &bytes[bytes.iter().rposition(|byte| *byte == b'/').map_or(0, |slash| slash + 1)..];
    let dot = name.iter().rposition(|byte| *byte == b'.').filter(|dot| *dot > 0)?;
    let ending = std::str::from_utf8(&name[dot + 1..]).ok()?;
    let is_shown = !ending.is_empty() && !ending.starts_with(' ') && !ending.chars().any(is_hidden);
    is_shown.then(|| ending.to_owned())
}

/// What of these files is ignored from now on, or kept in Git LFS.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Ignore {
    Files,
    Folder,
    Ending,
}

pub(crate) fn ignored(paths: &[RepoPath], what: Ignore) -> Vec<Ignored> {
    match what {
        Ignore::Files => paths.iter().cloned().map(Ignored::File).collect(),
        Ignore::Folder => paths.first().and_then(folder).map(Ignored::Folder).into_iter().collect(),
        Ignore::Ending => paths.first().and_then(ending).map(Ignored::Ending).into_iter().collect(),
    }
}

/// Lets Git LFS keep these from now on. `paths` are those that the user looks at.
pub(crate) fn keep_large(repo: Repo, what: Vec<Ignored>, paths: &[RepoPath]) {
    if !what.is_empty() {
        let files = meant(&what, paths);
        doing::run_in(repo, Command::TrackLargeFiles { what, files });
    }
}

/// Those of these files that this is about. Of several files only the first one's ending is chosen.
fn meant(what: &[Ignored], paths: &[RepoPath]) -> Vec<RepoPath> {
    let is_meant = |path: &&RepoPath| {
        what.iter().any(|what| match what {
            Ignored::File(file) => file == *path,
            Ignored::Folder(_) => false,
            Ignored::Ending(wanted) => ending(path).as_ref() == Some(wanted),
        })
    };
    paths.iter().filter(is_meant).cloned().collect()
}

/// The way out of files that are too large for the service: the words of its button, and what it does. They are not committed then: what Git LFS keeps
/// is written in `.gitattributes`, which the user sees in the list and commits with them.
pub(crate) fn way_into_lfs(repo: &Repo, large: &[RepoPath]) -> (String, impl Fn() + Send + Sync + 'static) {
    let (repo, kinds, large) = (repo.clone(), large_kinds(large), large.to_vec());
    (words_of_large(&kinds), move || keep_large(repo.clone(), kinds.clone(), &large))
}

/// What Git LFS has to keep so that none of these files is too large for the service: each ending once, and a file without one by its name.
fn large_kinds(paths: &[RepoPath]) -> Vec<Ignored> {
    let mut kinds = Vec::new();
    for path in paths {
        let kind = ending(path).map_or_else(|| Ignored::File(path.clone()), Ignored::Ending);
        if !kinds.contains(&kind) {
            kinds.push(kind);
        }
    }
    kinds
}

fn words_of_large(kinds: &[Ignored]) -> String {
    match kinds {
        [Ignored::Ending(ending)] => format!("Keep .{ending} files in Git LFS"),
        [_] => "Keep it in Git LFS".to_owned(),
        _ => "Keep files like these in Git LFS".to_owned(),
    }
}

/// Why [`Repo::path_of`] knows no place for a file.
pub(crate) fn no_place(path: &RepoPath) -> String {
    format!(
        "This system can't have a file with the name {}, or a folder on the way to it is a link that leads elsewhere. So it has no place on this computer.",
        shown::line(&path.to_string())
    )
}

/// The paths of files, one a line: in the repository, or whole as the system writes them. One that has no place on this computer or is no text is left out, and
/// that is said.
pub(crate) fn lines_of_paths(repo: &Repo, paths: &[RepoPath], is_whole: bool) -> String {
    let line = |path: &RepoPath| {
        if is_whole {
            text_of(path, repo.path_of(path).ok_or_else(|| no_place(path))?.to_str())
        } else {
            text_of(path, str::from_utf8(path.as_bytes()).ok())
        }
    };
    let (lines, trouble) = copied(paths.iter().map(line).collect());
    if let Some((title, text)) = trouble {
        notices::trouble(title, &text);
    }
    lines
}

/// The path as text, or why it can't be copied as one line: another name in its place would be a wrong one.
fn text_of(path: &RepoPath, text: Option<&str>) -> Result<String, String> {
    let text = text.filter(|text| !text.contains(char::is_control));
    text.map(str::to_owned).ok_or_else(|| format!("The name {} can't be written as one line of text.", shown::line(&path.to_string())))
}

/// The lines, and what is said of those that were left out.
fn copied(all: Vec<Result<String, String>>) -> (String, Option<(&'static str, String)>) {
    let count = all.len();
    let (mut lines, mut reasons) = (Vec::new(), Vec::new());
    for one in all {
        match one {
            Ok(line) => lines.push(line),
            Err(reason) => reasons.push(reason),
        }
    }
    let title = match (count, lines.len()) {
        (1, _) => "The path was not copied.",
        (_, 0) => "The paths were not copied.",
        _ => "Not every path was copied.",
    };
    let trouble = match (count, reasons.as_slice()) {
        (_, []) => None,
        (1, [reason]) => Some((title, reason.clone())),
        (_, [first, ..]) => {
            let left = reasons.len();
            Some((title, format!("{left} of {count} {} left out. {first}", if left == 1 { "was" } else { "were" })))
        }
    };
    (lines.join("\n"), trouble)
}

/// Discards the changes of these files, after the question if the settings want it. Whole repositories among them are always asked about, by name.
pub(crate) fn discard(repo: Repo, paths: Vec<RepoPath>) {
    if paths.is_empty() {
        return;
    }
    notices::action_begins();
    desk::spawn(async move {
        let repositories = match repo.repositories_among(&paths).await {
            Ok(repositories) => repositories,
            Err(failure) => {
                notices::failed("The changes were not discarded.", &failure, &[]);
                return;
            }
        };
        if !desk::settings().prompts.discard_changes && repositories.is_empty() {
            doing::run_in(repo, Command::Discard(paths));
            return;
        }
        // While it was looked at, the user can have gone to another repository or worktree: there the question would be about other files.
        if open::is_here(&repo) {
            let (spot, command) = (open::Spot::of(&repo), Command::Discard(paths.clone()));
            questions::ask(question_of_files(&paths, &repositories, move || doing::run_in(repo.clone(), command.clone())).of(spot));
        }
    });
}

fn question_of_files(paths: &[RepoPath], repositories: &[RepoPath], discard: impl Fn() + Send + Sync + 'static) -> Question {
    let (title, text) = discard_words(paths, repositories);
    let named = repositories.iter().map(|path| format!("{path} (a repository of its own)"));
    let others = paths.iter().filter(|path| !repositories.contains(path)).map(ToString::to_string);
    let question = Question::new(title, text).about(named.chain(others)).deleting("Discard", discard);
    // That one is asked whatever the settings say.
    if repositories.is_empty() { question.with_never_again(|settings| settings.prompts.discard_changes = false) } else { question }
}

/// Discards changed lines of the diff that is shown, after the question if the settings want it.
pub(crate) fn discard_lines(repo: Repo, view: &DiffView, picked: Vec<(usize, Vec<usize>)>) {
    let lines = by_hunk(repo.chosen_lines(view).len(), picked);
    let count: usize = lines.iter().map(Vec::len).sum();
    if count == 0 {
        return;
    }
    let (said, name) = (said(view, &lines), view.file().path.file_name());
    let command = view.discard(lines);
    if !desk::settings().prompts.discard_changes {
        doing::run_in(repo, command);
        return;
    }
    notices::action_begins();
    let spot = open::Spot::of(&repo);
    questions::ask(question_of_lines(count, &name, said, move || doing::run_in(repo.clone(), command.clone())).of(spot));
}

/// The lines themselves, as many as the question lists: the diff can have been read again since the menu was opened.
fn said(view: &DiffView, lines: &[Vec<usize>]) -> Vec<String> {
    let DiffContent::Text { hunks, .. } = &view.file().content else { return Vec::new() };
    let places = lines.iter().enumerate().flat_map(|(hunk, lines)| lines.iter().map(move |line| (hunk, *line)));
    places
        .filter_map(|(hunk, line)| {
            let kind = hunks.get(hunk)?.lines.get(line)?.kind;
            Some(line_said(kind, &view.copied(hunk, line).unwrap_or_default()))
        })
        .take(questions::NAMED)
        .collect()
}

/// "+ let bow = 3;", with the sign that the diff has.
fn line_said(kind: LineKind, text: &str) -> String {
    let sign = match kind {
        LineKind::Added => '+',
        LineKind::Deleted => '\u{2212}',
        LineKind::Context => ' ',
    };
    let text = text.trim();
    let start: String = text.chars().take(LINE_SAID).collect();
    let more = if start.len() < text.len() { "\u{2026}" } else { "" };
    format!("{sign} {}{more}", shown::line(&start))
}

fn question_of_lines(count: usize, name: &str, lines: Vec<String>, discard: impl Fn() + Send + Sync + 'static) -> Question {
    let what = if count == 1 { "1 changed line".to_owned() } else { format!("{count} changed lines") };
    Question::new(
        format!("Discard {what} of {name}?"),
        format!("The file as it is now goes to the {TRASH} first. Where there is none, you are asked again before anything is lost."),
    )
    .about_first(lines, count)
    .deleting("Discard", discard)
    .with_never_again(|settings| settings.prompts.discard_changes = false)
}

/// The places of the lines for each hunk of a diff with so many, in order.
pub(crate) fn by_hunk(hunks: usize, picked: Vec<(usize, Vec<usize>)>) -> Vec<Vec<usize>> {
    let most = picked.iter().map(|(hunk, _)| hunk + 1).max().unwrap_or_default();
    let mut all = vec![Vec::new(); hunks.max(most)];
    for (hunk, lines) in picked {
        all[hunk].extend(lines);
    }
    for lines in &mut all {
        lines.sort_unstable();
        lines.dedup();
    }
    all
}

fn discard_words(paths: &[RepoPath], repositories: &[RepoPath]) -> (String, String) {
    let title = match (paths, repositories) {
        ([one], [_]) => format!("Discard the whole repository {}?", one.file_name()),
        ([one], _) => format!("Discard the changes of {}?", one.file_name()),
        (more, _) => format!("Discard the changes of {}?", files(more.len())),
    };
    let trash = format!("They go to the {TRASH}. Where there is none, you are asked again before anything is lost.");
    let text = match repositories.len() {
        0 => trash,
        1 if paths.len() == 1 => format!(
            "It is a repository of its own, with commits that may be nowhere else. It goes to the {TRASH} as a whole. Where there is none, it stays."
        ),
        1 => format!(
            "{trash} One of them is a repository of its own, with commits that may be nowhere else. It goes to the {TRASH} as a whole; where there is none, it stays."
        ),
        number => format!(
            "{trash} {number} of them are repositories of their own, with commits that may be nowhere else. They go to the {TRASH} as a whole; where there is none, they stay."
        ),
    };
    (title, text)
}

/// Opens a file in another program.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Outside {
    Editor,
    Usual,
    Folder,
}

pub(crate) fn open_outside(repo: &Repo, path: &RepoPath, program: Outside) {
    let Some(core) = open::core() else { return };
    let Some(path) = repo.path_of(path) else {
        return notices::trouble(if program == Outside::Folder { NOT_SHOWN } else { NOT_OPENED }, &no_place(path));
    };
    desk::spawn(async move {
        let path: PathBuf = path;
        let (answer, title) = match program {
            Outside::Editor => (core.open_in_editor(&path, None).await, "The editor could not be opened."),
            Outside::Folder => (core.show_in_folder(&path, None).await, NOT_SHOWN),
            Outside::Usual => {
                let answer = core.open_file(&path, None).await;
                if matches!(answer, Ok(false)) {
                    let text = "It is a program, and opening it would run it. Its folder is shown instead.";
                    notices::trouble("The file was not opened.", text);
                }
                (answer.map(|_| ()), NOT_OPENED)
            }
        };
        if let Err(failure) = answer {
            notices::failed(title, &failure, &[]);
        }
    });
}

/// The commands about all changes.
pub(crate) fn add_to(table: &mut Table) {
    for id in [CommandId::FilterChanges, CommandId::GoToSummary, CommandId::Changes, CommandId::StashedChanges] {
        table.handle(id, Handler::Window);
    }
    table.handle(CommandId::DiscardAll, Handler::does(discard_all));
    table.handle(CommandId::StashAll, Handler::does(|| doing::run(Command::Stash { replace: false })));
}

fn discard_all() {
    let Some((repo, status)) = open::repo().and_then(|repo| repo.status().map(|status| (repo, status))) else { return };
    let paths = status.changes.iter().map(|change| change.path.clone()).collect();
    discard(repo, paths);
}

#[cfg(test)]
mod tests {
    use asya_for_git_model::SubmoduleState;

    use super::*;

    fn paths(names: &[&str]) -> Vec<RepoPath> {
        names.iter().map(|name| RepoPath::new(*name).unwrap()).collect()
    }

    #[test]
    fn a_file_without_a_place_is_named_as_it_can_be_read() {
        let text = no_place(&paths(&["sails/bow\u{202e}txt. "])[0]);
        assert!(text.contains("sails/bow\\u{202e}txt. ,") && !text.contains('\u{202e}'), "{text}");
    }

    fn list(names: &[&str]) -> Listed {
        Listed::new(paths(names))
    }

    fn chosen(selected: &Selected, all: &Listed) -> Vec<usize> {
        selected.places(all)
    }

    fn change(folder: &str, name: &str) -> ChangeRow {
        ChangeRow {
            path: RepoPath::new(format!("{folder}{name}")).unwrap(),
            folder: folder.into(),
            name: name.into(),
            from: None,
            kind: ChangeKind::Modified,
            conflict: None,
            submodule: None,
            is_untracked: false,
            tick: Tick::All,
        }
    }

    #[test]
    fn rows_are_selected_alone_by_ranges_and_one_by_one() {
        let all = list(&["a", "b", "c", "d"]);
        let mut selected = Selected::default();
        selected.choose(&all, 1, Choice::Only);
        selected.choose(&all, 3, Choice::Range);
        assert_eq!(chosen(&selected, &all), [1, 2, 3]);
        selected.choose(&all, 0, Choice::Range);
        assert_eq!(chosen(&selected, &all), [0, 1], "a range keeps its beginning");
        selected.choose(&all, 3, Choice::Toggle);
        selected.choose(&all, 0, Choice::Toggle);
        assert_eq!(chosen(&selected, &all), [1, 3]);
        assert_eq!(selected.only(), None);
        selected.choose(&all, 9, Choice::Only);
        assert_eq!(chosen(&selected, &all), [1, 3], "a row that is not there changes nothing");
    }

    #[test]
    fn when_the_selected_file_goes_the_next_one_is_looked_at() {
        let all = list(&["a", "b", "c"]);
        let mut selected = Selected::default();
        selected.keep(&all);
        assert_eq!(chosen(&selected, &all), [0], "the first, to begin with");
        selected.choose(&all, 1, Choice::Only);
        let left = list(&["a", "c"]);
        selected.keep(&left);
        assert_eq!(selected.only(), Some(&left[1]));
        selected.keep(&Listed::default());
        assert_eq!(selected.only(), None);
    }

    #[test]
    fn the_menu_stays_about_the_files_it_was_opened_for() {
        let mut new = change("src/", "bow.rs");
        new.is_untracked = true;
        let all = Listed::new(vec![new.path.clone(), change("", "hull.rs").path]);
        let mut selected = Selected::default();
        selected.choose(&all, 0, Choice::Only);
        let menu = ForMenu::new(vec![new.clone()]);
        // It is clean now, and the next one is selected in its place.
        selected.keep(&list(&["hull.rs"]));
        assert_eq!(selected.only().unwrap().to_string(), "hull.rs");
        assert_eq!(menu.paths, [new.path.clone()]);
        assert_eq!((menu.folder.as_str(), menu.ending.as_str()), ("src", "rs"));
        assert!(menu.can_ignore && menu.can_open && menu.can_keep_large);
        let both = ForMenu::new(vec![new.clone(), change("", "hull.rs")]);
        assert!(!both.can_ignore && !both.can_open && both.can_keep_large && both.paths.len() == 2);
        new.kind = ChangeKind::Deleted;
        let gone = ForMenu::new(vec![new]);
        assert!(!gone.can_open && !gone.can_keep_large);
        assert!(ForMenu::new(Vec::new()) == ForMenu::default(), "for none nothing can be done");
        let mut linked = both.clone();
        linked.look_for_links(|_| false);
        assert_eq!(linked, both);
        linked.look_for_links(|path| path.to_string() == "hull.rs");
        assert!(!linked.can_keep_large && linked.paths == both.paths);
    }

    #[test]
    fn the_menu_says_whether_its_files_are_included() {
        let with = |ticks: &[Tick]| ForMenu::new(ticks.iter().map(|tick| ChangeRow { tick: *tick, ..change("", "bow.rs") }).collect()).tick;
        assert_eq!([with(&[]), with(&[Tick::All, Tick::All])], [None, Some(Tick::All)]);
        assert_eq!(with(&[Tick::Nothing, Tick::Nothing]), Some(Tick::Nothing));
        assert_eq!([with(&[Tick::All, Tick::Nothing]), with(&[Tick::Some])], [Some(Tick::Some), Some(Tick::Some)]);
    }

    #[test]
    fn an_ending_is_taken_as_it_is_written_and_never_as_a_pattern() {
        let of = |path: &str| ending(&RepoPath::new(path).unwrap());
        assert_eq!(of("art/Bow.PSD").as_deref(), Some("PSD"));
        assert_eq!(of("a.tar.gz").as_deref(), Some("gz"));
        assert_eq!(of("gemi.\u{15f}").as_deref(), Some("\u{15f}"));
        for none in [".gitignore", "LICENSE", "a.b/c", "bow.", "Mr. Bow", "bow.\u{202e}gpj", "bow.a\nb"] {
            assert_eq!(of(none), None, "{none}");
        }
    }

    #[test]
    fn what_can_not_be_copied_is_counted() {
        let ok = |text: &str| Ok(text.to_owned());
        let no = |text: &str| Err(text.to_owned());
        assert_eq!(copied(vec![ok("/a"), ok("/b")]), ("/a\n/b".to_owned(), None));
        assert_eq!(copied(vec![no("No place.")]), (String::new(), Some(("The path was not copied.", "No place.".to_owned()))));
        let (lines, trouble) = copied(vec![ok("/a"), no("No place."), no("No text.")]);
        assert_eq!((lines.as_str(), trouble), ("/a", Some(("Not every path was copied.", "2 of 3 were left out. No place.".to_owned()))));
        assert_eq!(copied(vec![no("No place."), no("No text.")]).1.unwrap().0, "The paths were not copied.");
    }

    #[test]
    fn only_text_of_one_line_is_copied() {
        let of = |name: &[u8]| {
            let path = RepoPath::new(name).unwrap();
            text_of(&path, str::from_utf8(path.as_bytes()).ok())
        };
        assert_eq!(of("sails/bow ş.txt".as_bytes()), Ok("sails/bow ş.txt".to_owned()));
        for name in [&b"caf\xe9.txt"[..], b"bow\nrm -r keel"] {
            let reason = of(name).unwrap_err();
            assert!(reason.contains("can't be written as one line of text") && !reason.contains('\n'), "{reason}");
        }
    }

    #[test]
    fn git_lfs_keeps_each_kind_once() {
        let kinds = large_kinds(&paths(&["a/bow.psd", "sail.psd", "raft", "mast.zip"]));
        let raft = Ignored::File(RepoPath::new("raft").unwrap());
        assert_eq!(kinds, [Ignored::Ending("psd".into()), raft.clone(), Ignored::Ending("zip".into())]);
        assert_eq!(words_of_large(&kinds), "Keep files like these in Git LFS");
        assert_eq!(words_of_large(&kinds[..1]), "Keep .psd files in Git LFS");
        assert_eq!(words_of_large(&[raft]), "Keep it in Git LFS");
        let all = paths(&["a/bow.psd", "sail.PSD", "raft", "a/raft", "mast.zip"]);
        assert_eq!(meant(&kinds[..2], &all), paths(&["a/bow.psd", "raft"]));
    }

    #[test]
    fn a_line_is_known_again_in_the_question() {
        assert_eq!(line_said(LineKind::Added, "\tlet bow = 3;"), "+ let bow = 3;");
        assert_eq!(line_said(LineKind::Deleted, "bow\u{202e}"), "\u{2212} bow\\u{202e}");
        let long = line_said(LineKind::Added, &"\u{fc}".repeat(LINE_SAID + 1));
        assert!(long.ends_with('\u{2026}') && long.chars().count() == LINE_SAID + 3);
    }

    #[test]
    fn the_view_hears_what_came_and_went() {
        let names = |names: &[&str]| paths(names);
        let old = names(&["a", "b", "c", "d"]);
        assert!(shifts(&old, &old).is_empty());
        let new = names(&["a", "c", "d", "e", "f"]);
        let all = shifts(&old, &new);
        assert_eq!(all, [Shift::Remove { first: 1, last: 1 }, Shift::Insert { first: 3, last: 4 }]);
        assert_eq!(all.iter().fold(old.len(), |count, shift| shift.count(count)), new.len());
        assert_eq!(shifts(&[], &new).iter().fold(0, |count, shift| shift.count(count)), 5);
    }

    #[test]
    fn a_row_is_read_out_with_all_that_is_seen() {
        let mut row = change("src/", "bow.rs");
        assert_eq!(spoken(&row), "src/bow.rs, modified, included");
        (row.kind, row.from, row.tick) = (ChangeKind::Renamed, Some("src/old.rs".into()), Tick::Some);
        assert_eq!(spoken(&row), "src/bow.rs, renamed, before: src/old.rs, partly included");
        row = change("", "hull");
        row.submodule = Some(SubmoduleState { commit: true, changes: false, untracked: true });
        row.tick = Tick::Nothing;
        assert_eq!(spoken(&row), "hull, modified, submodule with another commit and new files, not included");
    }

    #[test]
    fn the_count_says_what_is_hidden() {
        assert_eq!([found(3, 3, false), found(1, 3, false), found(1, 1, false)], ["3 files", "1 of 3 files", "1 file"]);
        assert!(found(5, 5, true).contains("no commit"));
    }

    #[test]
    fn files_folders_and_endings_are_ignored() {
        let all = paths(&["build/plan.log", "b.log"]);
        assert_eq!(ignored(&all, Ignore::Files).len(), 2);
        assert_eq!(ignored(&all, Ignore::Folder), [Ignored::Folder(RepoPath::new("build").unwrap())]);
        assert_eq!(ignored(&all, Ignore::Ending), [Ignored::Ending("log".into())]);
        assert!(ignored(&paths(&["LICENSE"]), Ignore::Folder).is_empty() && ignored(&paths(&["LICENSE"]), Ignore::Ending).is_empty());
    }

    #[test]
    fn lines_are_given_for_each_hunk_in_order() {
        assert_eq!(by_hunk(3, vec![(1, vec![4, 2]), (1, vec![2])]), [vec![], vec![2, 4], vec![]]);
        assert_eq!(by_hunk(0, vec![(1, vec![0])]), [vec![], vec![0]]);
    }

    #[test]
    fn a_repository_among_the_files_is_named_as_one() {
        let all = paths(&["hull.rs", "boats/keel"]);
        let (title, text) = discard_words(&all, &all[1..]);
        assert!(title == "Discard the changes of 2 files?" && text.contains("One of them is a repository of its own"), "{text}");
        let (title, text) = discard_words(&all[1..], &all[1..]);
        assert!(title == "Discard the whole repository keel?" && text.contains("it stays"), "{text}");
        let (_, text) = discard_words(&all, &[]);
        assert!(!text.contains("repositor"), "{text}");
    }

    #[test]
    fn lines_go_only_after_the_answer() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let gone = Arc::new(AtomicUsize::new(0));
        let ask = || {
            let gone = Arc::clone(&gone);
            questions::ask(question_of_lines(2, "bow.rs", vec!["+ Longer bow".into()], move || {
                gone.fetch_add(1, Ordering::SeqCst);
            }));
            questions::shown()
        };
        let shown = ask();
        assert_eq!((shown.title.as_str(), shown.deletes, shown.can_stop_asking), ("Discard 2 changed lines of bow.rs?", true, true));
        assert!(shown.text.contains(TRASH) && shown.lines == ["+ Longer bow", "and 1 more"]);
        questions::answer(shown.number, None, true);
        assert_eq!(gone.load(Ordering::SeqCst), 0, "nothing goes at Cancel");
        let shown = ask();
        questions::answer(shown.number - 1, Some(0), false);
        assert_eq!(gone.load(Ordering::SeqCst), 0, "an answer to an older question is none to this one");
        questions::answer(shown.number, Some(0), false);
        assert_eq!(gone.load(Ordering::SeqCst), 1);
    }
}
