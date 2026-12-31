//! How wide the panes are. The user pulls at the lines between them, or uses the keys; the width is kept.

use asya_for_git_store::Panes;

use crate::{commands, desk, desk::News};

/// How much one step of the keys is, as `Theme.splitStep`, several at once.
const STEP: i32 = 40;

/// A pane whose width is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Pane {
    Sidebar,
    CommitFiles,
    Repository,
    Worktree,
    Branch,
}

impl Pane {
    /// As QML calls it.
    pub(crate) fn named(name: &str) -> Option<Self> {
        Some(match name {
            "sidebar" => Self::Sidebar,
            "commitFiles" => Self::CommitFiles,
            "repository" => Self::Repository,
            "worktree" => Self::Worktree,
            "branch" => Self::Branch,
            _ => return None,
        })
    }

    /// The narrowest and the widest, as in `Theme.qml`.
    const fn limits(self) -> (i32, i32) {
        match self {
            Self::Sidebar | Self::CommitFiles => (220, 600),
            Self::Repository | Self::Worktree | Self::Branch => (180, 480),
        }
    }

    fn of(self, panes: &Panes) -> u32 {
        match self {
            Self::Sidebar => panes.sidebar,
            Self::CommitFiles => panes.commit_files,
            Self::Repository => panes.repository,
            Self::Worktree => panes.worktree,
            Self::Branch => panes.branch,
        }
    }

    fn set(self, panes: &mut Panes, width: u32) {
        *(match self {
            Self::Sidebar => &mut panes.sidebar,
            Self::CommitFiles => &mut panes.commit_files,
            Self::Repository => &mut panes.repository,
            Self::Worktree => &mut panes.worktree,
            Self::Branch => &mut panes.branch,
        }) = width;
    }

    /// Its width; the file may say anything.
    pub(crate) fn width(self, panes: &Panes) -> i32 {
        let (least, most) = self.limits();
        i32::try_from(self.of(panes)).unwrap_or(most).clamp(least, most)
    }
}

/// Makes a pane so wide.
pub(crate) fn set(pane: Pane, width: i32) {
    let (least, most) = pane.limits();
    // Between two positive numbers.
    let width = width.clamp(least, most).unsigned_abs();
    desk::change_state(|state| pane.set(&mut state.panes, width));
    desk::news().tell(&News::Frame);
}

/// Makes the sidebar wider or narrower by keys.
pub(crate) fn step(way: i32) {
    set(Pane::Sidebar, Pane::Sidebar.width(&desk::state().panes) + way * STEP);
}

/// Says whether the commands for it make sense.
pub(crate) fn tell_commands(sidebar_is_shown: bool) {
    let width = Pane::Sidebar.width(&desk::state().panes);
    let (least, most) = Pane::Sidebar.limits();
    desk::set_commands(commands::pane_commands(sidebar_is_shown.then_some((width < most, width > least))));
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [(&str, Pane); 5] = [
        ("sidebar", Pane::Sidebar),
        ("commitFiles", Pane::CommitFiles),
        ("repository", Pane::Repository),
        ("worktree", Pane::Worktree),
        ("branch", Pane::Branch),
    ];

    #[test]
    fn a_width_from_the_file_is_kept_within_its_limits() {
        for (name, pane) in ALL {
            assert_eq!(Pane::named(name), Some(pane));
            let mut panes = Panes::default();
            let usual = pane.width(&panes);
            assert_eq!(u32::try_from(usual).unwrap(), pane.of(&panes), "the first width is within them");
            for (written, shown) in [(0, pane.limits().0), (u32::MAX, pane.limits().1), (300, 300)] {
                pane.set(&mut panes, written);
                assert_eq!(pane.width(&panes), shown);
            }
        }
        assert_eq!(Pane::named("window"), None);
    }

    #[test]
    fn the_limits_are_the_themes() {
        let theme = std::fs::read_to_string(concat!(env!("CARGO_MANIFEST_DIR"), "/qml/Theme.qml")).unwrap();
        let token = |name: &str| -> i32 {
            let start = format!("readonly property int {name}: ");
            theme.lines().find_map(|line| line.trim().strip_prefix(&start)).unwrap().parse().unwrap()
        };
        assert_eq!(Pane::Sidebar.limits(), (token("sidebarMin"), token("sidebarMax")));
        assert_eq!(Pane::Branch.limits(), (token("toolbarPartMin"), token("toolbarPartMax")));
        assert_eq!(super::super::place::SMALLEST, (token("windowMinWidth"), token("windowMinHeight")));
    }
}
