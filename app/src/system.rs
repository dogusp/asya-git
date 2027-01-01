//! Which system this is, for the few things that are said or pressed another way on each.

/// The three systems.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum System {
    /// Linux.
    Linux,
    /// Windows.
    Windows,
    /// macOS.
    Mac,
}

impl System {
    /// The one this program was built for.
    pub const HERE: Self = if cfg!(windows) {
        Self::Windows
    } else if cfg!(target_os = "macos") {
        Self::Mac
    } else {
        Self::Linux
    };

    /// As QML knows it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Linux => "linux",
            Self::Windows => "windows",
            Self::Mac => "macos",
        }
    }
}

/// What the system calls the place deleted files go to, inside a sentence.
pub(crate) const TRASH: &str = match System::HERE {
    System::Linux => "trash",
    System::Windows => "Recycle Bin",
    System::Mac => "Trash",
};
