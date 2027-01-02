//! What is remembered of one repository.

use std::{
    fmt,
    path::{Path, PathBuf},
};

use asya_for_git_model::{BranchName, ObjectId, RemoteAddress, RepositoryId, TagName};
use serde::{Deserialize, Deserializer, Serialize, de::Error as _};
use serde_json::Value;

use super::{HIGHEST, account::AccountChoice};
use crate::{
    kept::{List, Other},
    moment::Moment,
    path,
};

/// So many branches used last are remembered: more than the list of branches shows, as some of them are deleted meanwhile.
const BRANCHES_MOST: usize = 20;
/// So many new tags that were deleted are remembered, for the case that one is taken back.
const DELETED_MOST: usize = 20;

/// A repository in the list of the app.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedRepository {
    #[serde(deserialize_with = "number")]
    id: RepositoryId,
    /// Its folder.
    #[serde(with = "path")]
    pub folder: PathBuf,
    /// The name the user gave it here.
    #[serde(default)]
    pub alias: Option<String>,
    /// When it was open last.
    #[serde(default)]
    pub opened: Option<Moment>,
    /// The account it uses, if the user chose one.
    #[serde(default)]
    pub account: Option<AccountChoice>,
    /// Its main worktree, when `folder` is another one.
    #[serde(default, with = "path::option")]
    pub main_worktree: Option<PathBuf>,
    /// The worktree that was chosen last.
    #[serde(default, with = "path::option")]
    pub last_worktree: Option<PathBuf>,
    /// What the user agreed to that this repository starts.
    #[serde(default)]
    trust: Option<Trust>,
    #[serde(default)]
    fork: Option<ForkChoice>,
    /// When its remotes were asked last.
    #[serde(default)]
    pub fetched: Option<Moment>,
    /// The address of the remote it goes by, as it was seen last. It has no password in it.
    #[serde(default, with = "address")]
    pub remote: Option<RemoteAddress>,
    /// The user chose a folder of this computer as a remote here. Otherwise none is reached: somebody else may have written it into the configuration.
    #[serde(default)]
    pub folder_remotes: bool,
    /// Whether its folder was gone when it was looked for last.
    #[serde(default)]
    pub missing: bool,
    #[serde(default, with = "path::branches")]
    branches: Vec<BranchName>,
    #[serde(default)]
    new_tags: List<NewTag>,
    #[serde(default)]
    drafts: List<Draft>,
    #[serde(flatten)]
    other: Other,
}

/// What the user has a fork for. New branches, pull requests and issues go by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum ForkUse {
    /// To give something to the project it was forked from.
    Parent,
    /// For work of one's own.
    Own,
}

/// The same as it stands in the file.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
enum ForkChoice {
    Known(ForkUse),
    /// Of a newer version. It is written back as it was.
    Unknown(Value),
}

/// Nobody knows what an unknown one says, so a log does not get it.
impl fmt::Debug for ForkChoice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Known(choice) => fmt::Debug::fmt(choice, f),
            Self::Unknown(_) => f.write_str("unknown"),
        }
    }
}

/// What the user agreed to that a repository starts: programs in its configuration and its hooks.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Trust {
    /// Stands for exactly the list the user saw.
    pub hash: String,
    /// When.
    pub given: Moment,
    #[serde(flatten)]
    other: Other,
}

/// A tag that was made here and was not sent to a remote yet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct NewTag {
    /// Its name.
    #[serde(with = "path::tag")]
    pub name: TagName,
    /// What the name stood for when it was made. If it stands for something else, somebody else made that tag.
    pub id: ObjectId,
    /// It was deleted here again. That can be taken back, and then it waits again.
    #[serde(default)]
    deleted: bool,
    #[serde(flatten)]
    other: Other,
}

/// A commit message that is being written.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Draft {
    /// The worktree it is for.
    #[serde(with = "path")]
    worktree: PathBuf,
    /// Its first line.
    #[serde(default)]
    pub summary: String,
    /// The rest.
    #[serde(default)]
    pub description: String,
    /// Who else wrote it: `Name <address>`.
    #[serde(default)]
    pub co_authors: Vec<String>,
    #[serde(flatten)]
    other: Other,
}

/// What is typed does not belong into a log.
impl fmt::Debug for Draft {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Draft").field("summary", &self.summary.len()).field("description", &self.description.len()).finish_non_exhaustive()
    }
}

impl Draft {
    /// This text, for no worktree yet.
    #[must_use]
    pub fn new(summary: impl Into<String>, description: impl Into<String>, co_authors: Vec<String>) -> Self {
        Self { worktree: PathBuf::new(), summary: summary.into(), description: description.into(), co_authors, other: Other::default() }
    }

    /// Whether nothing was typed.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.summary.is_empty() && self.description.is_empty() && self.co_authors.is_empty()
    }
}

impl SavedRepository {
    pub(super) fn new(id: RepositoryId, folder: PathBuf) -> Self {
        Self {
            id,
            folder,
            alias: None,
            opened: None,
            account: None,
            main_worktree: None,
            last_worktree: None,
            trust: None,
            fork: None,
            fetched: None,
            remote: None,
            folder_remotes: false,
            missing: false,
            branches: Vec::new(),
            new_tags: List::default(),
            drafts: List::default(),
            other: Other::default(),
        }
    }

    pub(super) fn renumber(&mut self, id: RepositoryId) {
        self.id = id;
    }

    /// Its number.
    #[must_use]
    pub fn id(&self) -> RepositoryId {
        self.id
    }

    /// Whether the user agreed to exactly the list that `hash` stands for.
    #[must_use]
    pub fn trusts(&self, hash: &str) -> bool {
        self.trust.as_ref().is_some_and(|trust| trust.hash == hash)
    }

    /// What the user agreed to last.
    #[must_use]
    pub fn trust(&self) -> Option<&Trust> {
        self.trust.as_ref()
    }

    /// Remembers that the user agrees to the list that `hash` stands for, and to no other.
    pub fn give_trust(&mut self, hash: impl Into<String>, now: Moment) {
        self.trust = Some(Trust { hash: hash.into(), given: now, other: Other::default() });
    }

    /// Takes it back.
    pub fn withdraw_trust(&mut self) {
        self.trust = None;
    }

    /// What the user has this fork for. None if nobody chose yet, or chose something that this version does not know.
    #[must_use]
    pub fn fork_use(&self) -> Option<ForkUse> {
        match self.fork {
            Some(ForkChoice::Known(choice)) => Some(choice),
            _ => None,
        }
    }

    /// Remembers what the user has this fork for; None forgets it.
    pub fn set_fork_use(&mut self, choice: Option<ForkUse>) {
        self.fork = choice.map(ForkChoice::Known);
    }

    /// The branches used last, the newest first.
    #[must_use]
    pub fn recent_branches(&self) -> &[BranchName] {
        &self.branches
    }

    /// Remembers that `branch` was used now.
    pub fn use_branch(&mut self, branch: BranchName) {
        self.forget_branch(&branch);
        self.branches.insert(0, branch);
        self.branches.truncate(BRANCHES_MOST);
    }

    /// Forgets a branch that is gone.
    pub fn forget_branch(&mut self, branch: &BranchName) {
        self.branches.retain(|used| used != branch);
    }

    /// The tags that were made here and not sent to a remote yet, the oldest first. Git itself does not know which these are.
    pub fn new_tags(&self) -> impl Iterator<Item = &NewTag> {
        self.new_tags.iter().filter(|tag| !tag.deleted)
    }

    /// Whether a tag is remembered: one that waits, or one that was deleted here and can come back.
    #[must_use]
    pub fn remembers_tags(&self) -> bool {
        !self.new_tags.is_empty()
    }

    /// Remembers that the tag was made here and stands for `id`. One of the same name is over.
    pub fn note_tag(&mut self, name: TagName, id: ObjectId) {
        self.new_tags.retain(|tag| tag.name != name);
        self.new_tags.push(NewTag { name, id, deleted: false, other: Other::default() });
    }

    /// Forgets tags that were sent, or are not to be sent.
    pub fn forget_tags(&mut self, names: &[TagName]) {
        self.new_tags.retain(|tag| tag.deleted || !names.contains(&tag.name));
    }

    /// Forgets those that wait and for which `is_there` says that they are gone or are others now.
    pub fn forget_other_tags(&mut self, is_there: impl Fn(&NewTag) -> bool) {
        self.new_tags.retain(|tag| tag.deleted || is_there(tag));
    }

    /// The tag was deleted here. It does not wait any more, unless that is taken back.
    pub fn tag_deleted(&mut self, name: &TagName) {
        self.new_tags.iter_mut().filter(|tag| tag.name == *name).for_each(|tag| tag.deleted = true);
        let deleted = self.new_tags.iter().filter(|tag| tag.deleted).count();
        let mut too_many = deleted.saturating_sub(DELETED_MOST);
        self.new_tags.retain(|tag| {
            let goes = tag.deleted && too_many > 0;
            too_many -= usize::from(goes);
            !goes
        });
    }

    /// Something was taken back: a deleted tag can be there again, and a taken back deletion can have been done once more.
    pub fn look_at_tags(&mut self, is_there: impl Fn(&NewTag) -> bool) {
        self.new_tags.iter_mut().for_each(|tag| tag.deleted = !is_there(tag));
    }

    /// The message being written for a worktree.
    #[must_use]
    pub fn draft(&self, worktree: &Path) -> Option<&Draft> {
        self.drafts.iter().find(|draft| draft.worktree == worktree)
    }

    /// Keeps what is typed for a worktree; an empty one is forgotten.
    pub fn keep_draft(&mut self, worktree: &Path, mut draft: Draft) {
        let there = self.drafts.iter().position(|kept| kept.worktree == worktree);
        worktree.clone_into(&mut draft.worktree);
        match there {
            Some(place) if draft.is_empty() => drop(self.drafts.remove(place)),
            Some(place) => {
                draft.other = std::mem::take(&mut self.drafts[place].other);
                self.drafts[place] = draft;
            }
            None if draft.is_empty() => {}
            None => self.drafts.push(draft),
        }
    }
}

/// An address as text. Whatever could open something in it was left behind when it was read.
mod address {
    use asya_for_git_model::RemoteAddress;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    use serde_json::Value;

    #[allow(clippy::ref_option, reason = "serde asks for this form")]
    pub(super) fn serialize<S: Serializer>(address: &Option<RemoteAddress>, serializer: S) -> Result<S::Ok, S::Error> {
        address.as_ref().map(RemoteAddress::to_git).serialize(serializer)
    }

    /// One that can't be read is none: it is found again, and the repository must not go for it.
    pub(super) fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Option<RemoteAddress>, D::Error> {
        let value = Value::deserialize(deserializer)?;
        Ok(value.as_str().and_then(|text| RemoteAddress::parse(text).ok()))
    }
}

fn number<'de, D: Deserializer<'de>>(deserializer: D) -> Result<RepositoryId, D::Error> {
    let id = RepositoryId::deserialize(deserializer)?;
    if id.0 <= HIGHEST { Ok(id) } else { Err(D::Error::custom("no number of a repository")) }
}
