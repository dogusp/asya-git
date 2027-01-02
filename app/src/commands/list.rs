//! The commands themselves, in the order of the menus.

use crate::system::System;

/// A menu of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Menu {
    /// File.
    File,
    /// Edit.
    Edit,
    /// View.
    View,
    /// Repository.
    Repository,
    /// Branch.
    Branch,
    /// Help.
    Help,
}

impl Menu {
    /// Its name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::File => "File",
            Self::Edit => "Edit",
            Self::View => "View",
            Self::Repository => "Repository",
            Self::Branch => "Branch",
            Self::Help => "Help",
        }
    }
}

/// What has to be there for a command to make sense at all.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Needs {
    Nothing,
    Repository,
}

/// What the table says of a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Command {
    /// What QML calls it.
    pub name: &'static str,
    /// Where it stands.
    pub menu: Menu,
    title: &'static str,
    keys: &'static str,
    pub(super) needs: Needs,
}

/// `Id "name" Menu "Words…" "Keys" Needs;`. Keys are written as on Linux and Windows; `Ctrl` is Cmd on a Mac, `Meta` its Control.
macro_rules! commands {
    ($($id:ident $name:literal $menu:ident $title:literal $keys:literal $needs:ident;)*) => {
        /// Everything the app can be told to do.
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum CommandId {
            $(#[doc = $title] $id,)*
        }

        impl CommandId {
            /// All of them, in the order of the menus.
            pub const ALL: &[Self] = &[$(Self::$id),*];

            /// What the table says of it.
            #[must_use]
            pub const fn command(self) -> &'static Command {
                match self {
                    $(Self::$id => &Command { name: $name, menu: Menu::$menu, title: $title, keys: $keys, needs: Needs::$needs },)*
                }
            }
        }
    };
}

commands! {
    NewRepository "new-repository" File "New repository…" "Ctrl+N" Nothing;
    AddRepository "add-repository" File "Add local repository…" "Ctrl+O" Nothing;
    CloneRepository "clone-repository" File "Clone repository…" "Ctrl+Shift+O" Nothing;
    Settings "settings" File "Settings…" "Ctrl+," Nothing;
    TerminalCommand "terminal-command" File "Install the command asya-for-git…" "" Nothing;
    Exit "exit" File "Exit" "Ctrl+Q" Nothing;

    Undo "undo" Edit "Undo" "Ctrl+Z" Nothing;
    Redo "redo" Edit "Redo" "Ctrl+Shift+Z" Nothing;
    Cut "cut" Edit "Cut" "Ctrl+X" Nothing;
    Copy "copy" Edit "Copy" "Ctrl+C" Nothing;
    Paste "paste" Edit "Paste" "Ctrl+V" Nothing;
    SelectAll "select-all" Edit "Select all" "Ctrl+A" Nothing;
    Find "find" Edit "Find…" "Ctrl+F" Repository;

    Changes "changes" View "Changes" "Ctrl+1" Repository;
    History "history" View "History" "Ctrl+2" Repository;
    Repositories "repositories" View "Repositories" "Ctrl+T" Nothing;
    Worktrees "worktrees" View "Worktrees" "Ctrl+Alt+W" Repository;
    Branches "branches" View "Branches" "Ctrl+B" Repository;
    GoToSummary "go-to-summary" View "Go to summary" "Ctrl+G" Repository;
    StashedChanges "stashed-changes" View "Show stashed changes" "Ctrl+H" Repository;
    FilterChanges "filter-changes" View "Filter changes" "Ctrl+L" Repository;
    FullScreen "full-screen" View "Full screen" "F11" Nothing;
    TextUsual "text-usual" View "Usual text size" "Ctrl+0" Nothing;
    TextLarger "text-larger" View "Larger text" "Ctrl++" Nothing;
    TextSmaller "text-smaller" View "Smaller text" "Ctrl+-" Nothing;
    PaneWider "pane-wider" View "Make pane wider" "Ctrl+9" Repository;
    PaneNarrower "pane-narrower" View "Make pane narrower" "Ctrl+8" Repository;

    Push "push" Repository "Push" "Ctrl+P" Repository;
    Pull "pull" Repository "Pull" "Ctrl+Shift+P" Repository;
    Fetch "fetch" Repository "Fetch" "Ctrl+Shift+T" Repository;
    RemoveRepository "remove-repository" Repository "Remove…" "Ctrl+Backspace" Repository;
    ViewAtService "view-at-service" Repository "View in the browser" "Ctrl+Shift+G" Repository;
    OpenTerminal "open-terminal" Repository "Open in the terminal" "Ctrl+`" Repository;
    ShowInFolder "show-in-folder" Repository "Show in the file manager" "Ctrl+Shift+F" Repository;
    OpenEditor "open-editor" Repository "Open in the editor" "Ctrl+Shift+A" Repository;
    OpenOtherEditor "open-other-editor" Repository "Open in another editor…" "Ctrl+Shift+Alt+A" Repository;
    CreateIssue "create-issue" Repository "Create issue in the browser" "Ctrl+I" Repository;
    NewWorktree "new-worktree" Repository "New worktree…" "Ctrl+Shift+W" Repository;
    UpdateSubmodules "update-submodules" Repository "Update submodules" "" Repository;
    GetLargeFiles "get-large-files" Repository "Get large files" "" Repository;
    BringBack "bring-back" Repository "Bring something back…" "" Repository;
    RepositorySettings "repository-settings" Repository "Repository settings…" "" Repository;

    NewBranch "new-branch" Branch "New branch…" "Ctrl+Shift+N" Repository;
    RenameBranch "rename-branch" Branch "Rename…" "Ctrl+Shift+R" Repository;
    DeleteBranch "delete-branch" Branch "Delete…" "Ctrl+Shift+D" Repository;
    DiscardAll "discard-all" Branch "Discard all changes…" "Ctrl+Shift+Backspace" Repository;
    StashAll "stash-all" Branch "Stash all changes" "Ctrl+Shift+S" Repository;
    UpdateFromDefault "update-from-default" Branch "Update from the default branch" "Ctrl+Shift+U" Repository;
    CompareToBranch "compare-to-branch" Branch "Compare to branch" "Ctrl+Shift+B" Repository;
    Merge "merge" Branch "Merge into this branch…" "Ctrl+Shift+M" Repository;
    SquashAndMerge "squash-and-merge" Branch "Squash and merge into this branch…" "Ctrl+Shift+H" Repository;
    Rebase "rebase" Branch "Rebase this branch…" "Ctrl+Shift+E" Repository;
    CompareAtService "compare-at-service" Branch "Compare in the browser" "Ctrl+Shift+C" Repository;
    BranchAtService "branch-at-service" Branch "View branch in the browser" "Ctrl+Alt+B" Repository;
    PreviewPullRequest "preview-pull-request" Branch "Preview pull request" "Ctrl+Alt+P" Repository;
    PullRequest "pull-request" Branch "Create pull request" "Ctrl+R" Repository;

    Guide "guide" Help "Guide" "" Nothing;
    Shortcuts "shortcuts" Help "Keyboard shortcuts" "F1" Nothing;
    ReportProblem "report-problem" Help "Report a problem…" "" Nothing;
    ShowLogs "show-logs" Help "Show logs" "" Nothing;
    About "about" Help "About Asya for Git" "" Nothing;
}

impl CommandId {
    /// The one with this name.
    #[must_use]
    pub fn named(name: &str) -> Option<Self> {
        Self::ALL.iter().copied().find(|id| id.command().name == name)
    }

    /// Whether its keys belong to the field with the keyboard: the field has them already, and the menu only shows them.
    #[must_use]
    pub const fn belongs_to_fields(self) -> bool {
        matches!(self, Self::Undo | Self::Redo | Self::Cut | Self::Copy | Self::Paste | Self::SelectAll)
    }
}

impl Command {
    /// Its words in the menu.
    #[must_use]
    pub fn title(&self, system: System) -> &'static str {
        match (self.name, system) {
            ("show-in-folder", System::Mac) => "Show in Finder",
            ("show-in-folder", System::Windows) => "Show in Explorer",
            _ => self.title,
        }
    }

    /// Its keys, as `Theme.shownKeys` and Qt read them. Empty for none.
    #[must_use]
    pub fn keys(&self, system: System) -> &'static str {
        match (self.name, system) {
            // On a Mac these are the system's with Cmd, so GitHub Desktop takes Control there.
            ("stashed-changes", System::Mac) => "Meta+H",
            ("open-terminal", System::Mac) => "Meta+`",
            ("full-screen", System::Mac) => "Meta+Ctrl+F",
            _ => self.keys,
        }
    }

    /// All keys that do it, those of the menu first.
    pub(crate) fn all_keys(&self, system: System) -> impl Iterator<Item = &'static str> {
        // "+" is on the same key as "=" on many keyboards, where nobody presses Shift for it.
        let also = if self.name == "text-larger" { "Ctrl+=" } else { "" };
        [self.keys(system), also].into_iter().filter(|keys| !keys.is_empty())
    }
}
