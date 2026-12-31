//! What the store has to say to the user: what became of a file at the start, and what can't be written now.

use std::{fmt, path::PathBuf};

/// One of the two files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Document {
    /// `settings.json`.
    Settings,
    /// `state.json`.
    State,
}

impl Document {
    /// The name of the file.
    #[must_use]
    pub const fn file_name(self) -> &'static str {
        match self {
            Self::Settings => "settings.json",
            Self::State => "state.json",
        }
    }

    const fn holds(self) -> &'static str {
        match self {
            Self::Settings => "settings",
            Self::State => "list of repositories",
        }
    }
}

/// What was taken in place of a file.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Used {
    /// The last good copy.
    Copy,
    /// The app's own beginning: there was no good copy.
    Defaults,
}

/// Why a file is not written.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, thiserror::Error)]
pub enum Held {
    /// A newer version of the app wrote it.
    #[error("the file belongs to a newer version of Asya for Git")]
    Newer,
    /// It or its last good copy is there and can't be read, so nobody knows what would be written over. Looked at again now and then.
    #[error("the file can't be read")]
    Unreadable,
    /// Another running Asya for Git writes it. Looked at again now and then.
    #[error("another Asya for Git is running")]
    InUse,
}

/// Something found at the start.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Notice {
    /// The file was damaged.
    Damaged {
        /// Which one.
        document: Document,
        /// Where the damaged one is now. None if it could not be moved yet; it is before anything is written.
        kept: Option<PathBuf>,
        /// Where its copy is now, if that was damaged, too.
        kept_copy: Option<PathBuf>,
        /// What is used in its place.
        used: Used,
    },
    /// The file is gone and its copy was there.
    Missing(Document),
    /// A newer version of the app wrote it. What this version understands is used, and nothing is written.
    Newer(Document),
    /// It is there and can't be read, for this reason. Nothing is written over it.
    Unreadable(Document, String),
    /// Another running Asya for Git has it. Nothing is written.
    InUse(Document),
    /// These values are none this version knows. Settings among them stand at their beginning; entries of a list stay in the file.
    NotUnderstood(Document, Vec<String>),
}

impl Notice {
    /// Which file it is about.
    #[must_use]
    pub const fn document(&self) -> Document {
        match self {
            Self::Damaged { document, .. }
            | Self::Missing(document)
            | Self::Newer(document)
            | Self::Unreadable(document, _)
            | Self::InUse(document)
            | Self::NotUnderstood(document, _) => *document,
        }
    }
}

/// A sentence for the user.
impl fmt::Display for Notice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = self.document().holds();
        match self {
            Self::Damaged { kept, kept_copy, used, .. } => {
                write!(f, "The file with your {what} was damaged. ")?;
                f.write_str(match used {
                    Used::Copy => "The last good copy is used.",
                    Used::Defaults => "There was no good copy, so it starts anew.",
                })?;
                if let Some(kept) = kept {
                    write!(f, " The damaged file was kept as {}.", kept.display())?;
                }
                match kept_copy {
                    Some(kept) => write!(f, " The damaged copy was kept as {}.", kept.display()),
                    None => Ok(()),
                }
            }
            Self::Missing(_) => write!(f, "The file with your {what} was gone. The last good copy is used."),
            Self::Newer(_) => {
                write!(
                    f,
                    "A newer version of Asya for Git wrote the file with your {what}. What you change now lasts until you close the app."
                )
            }
            Self::Unreadable(_, reason) => {
                write!(f, "The file with your {what} can't be read: {reason}. What you change now lasts until you close the app.")
            }
            Self::InUse(_) => {
                write!(f, "Another Asya for Git is running and keeps your {what}. What you change here lasts until you close it.")
            }
            Self::NotUnderstood(_, values) => {
                write!(f, "The file with your {what} has values that are not known here: {}.", values.join(", "))
            }
        }
    }
}

/// Why a file could not be written. The values stay in memory.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum Trouble {
    /// No room. Tried again.
    #[error("the disk is full")]
    DiskFull,
    /// The folder or the disk can't be written to. Tried again.
    #[error("the folder can't be written to")]
    ReadOnly,
    /// It is not to be written at all, which was told at the start.
    #[error(transparent)]
    Held(#[from] Held),
    /// Anything else, in the system's words. Tried again.
    #[error("{0}")]
    Other(String),
}

/// What is only in memory now, and why.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Unsaved {
    /// The settings.
    pub settings: Option<Trouble>,
    /// The state.
    pub state: Option<Trouble>,
}

impl Unsaved {
    /// Whether all is on the disk, or on its way there.
    #[must_use]
    pub const fn is_nothing(&self) -> bool {
        self.settings.is_none() && self.state.is_none()
    }
}

impl std::error::Error for Unsaved {}

/// A sentence for each of the two.
impl fmt::Display for Unsaved {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let both = [(Document::Settings, &self.settings), (Document::State, &self.state)];
        let told = both.into_iter().filter_map(|(document, trouble)| Some((document, trouble.as_ref()?)));
        for (number, (document, trouble)) in told.enumerate() {
            let space = if number > 0 { " " } else { "" };
            write!(f, "{space}Your {} could not be saved: {trouble}.", document.holds())?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_notice_says_what_became_of_the_file() {
        let kept = Some("/c/settings.json.damaged-1".into());
        let notice = Notice::Damaged { document: Document::Settings, kept, kept_copy: None, used: Used::Copy }.to_string();
        assert!(notice.contains("last good copy") && notice.contains("settings.json.damaged-1"), "{notice}");
        let kept_copy = Some("/c/settings.json.bak.damaged-1".into());
        let notice = Notice::Damaged { document: Document::Settings, kept: None, kept_copy, used: Used::Defaults }.to_string();
        assert!(notice.contains("starts anew") && notice.contains("settings.json.bak.damaged-1"), "{notice}");
        let notice = Notice::NotUnderstood(Document::Settings, vec!["appearance.theme".into()]).to_string();
        assert!(notice.contains("appearance.theme"), "{notice}");
    }

    #[test]
    fn both_troubles_are_told() {
        let unsaved = Unsaved { settings: Some(Trouble::DiskFull), state: Some(Held::Newer.into()) };
        let text = unsaved.to_string();
        assert!(text.contains("disk is full") && text.contains("newer version"), "{text}");
        assert!(!unsaved.is_nothing() && Unsaved::default().is_nothing());
    }
}
