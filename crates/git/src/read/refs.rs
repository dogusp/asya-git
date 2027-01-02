//! Branches and tags: `git for-each-ref`. Its format ends every field with a NUL, so that no name or folder can be taken for two.

use std::ffi::OsString;

use asya_for_git_model::{Branch, BranchName, Failure, NotOnThisSystem, ObjectId, RefName, RemoteName, Tag, TagName, Upstream};

use crate::{
    Repository,
    bytes::{self, Malformed},
    run::Argument,
};

const BRANCH: &str = "--format=%(refname)%00%(objectname)%00%(committerdate:raw)%00%(contents:subject)%00%(symref)%00%(worktreepath)%00\
                      %(upstream)%00%(upstream:remotename)%00%(upstream:remoteref)%00%(upstream:track)%00";
const BRANCH_FIELDS: usize = 10;
const TAG: &str = "--format=%(refname)%00%(objecttype)%00%(objectname)%00%(*objecttype)%00%(*objectname)%00%(contents:subject)%00\
                   %(contents:body)%00";
const TAG_FIELDS: usize = 7;

/// The branches and tags of a repository.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Refs {
    /// Its own branches and those at its remotes.
    pub branches: Vec<Branch>,
    /// The branch each remote starts with (`refs/remotes/origin/HEAD`), where Git knows it.
    pub defaults: Vec<RefName>,
    /// The tags that stand at a commit.
    pub tags: Vec<Tag>,
}

impl Repository {
    /// All branches and tags.
    ///
    /// # Errors
    /// If git fails.
    pub async fn refs(&self) -> Result<Refs, Failure> {
        let branches = self.command("for-each-ref").option(BRANCH).value(&Below::Branches).value(&Below::Remotes).done();
        let tags = self.command("for-each-ref").option(TAG).value(&Below::Tags).done();
        let (branches, tags) = tokio::try_join!(branches, tags)?;
        let (mut branches, defaults) = parse_branches(&branches.stdout)?;
        for branch in &mut branches {
            // A branch that is checked out here is not elsewhere.
            if branch.elsewhere == self.layout().root {
                branch.elsewhere = None;
            }
        }
        Ok(Refs { branches, defaults, tags: parse_tags(&tags.stdout)? })
    }

    /// The newest commit of this branch. None if there is no such branch.
    ///
    /// # Errors
    /// If git fails.
    pub async fn tip_of(&self, branch: &BranchName) -> Result<Option<ObjectId>, Failure> {
        let name = branch.to_ref();
        Ok(self.branches_named(&name).await?.into_iter().find(|branch| branch.reference == name).map(|branch| branch.tip))
    }

    /// The tags whose commits are in the history of this commit: those that `git push --follow-tags` would think of.
    ///
    /// # Errors
    /// If there is no such commit, or git fails.
    pub async fn tags_in(&self, tip: &ObjectId) -> Result<Vec<TagName>, Failure> {
        let question = self.command("for-each-ref").option("--format=%(refname)%00").glued("--merged=", tip);
        Ok(parse_names(&question.value(&Below::Tags).done().await?.stdout)?)
    }

    /// The branch of this full name, and those in a folder of this name.
    pub(crate) async fn branches_named(&self, name: &RefName) -> Result<Vec<Branch>, Failure> {
        let answer = self.command("for-each-ref").option(BRANCH).value(name).done().await?;
        Ok(parse_branches(&answer.stdout)?.0)
    }
}

/// The folders of refs.
enum Below {
    Branches,
    Remotes,
    Tags,
}

impl Argument for Below {
    fn argument(&self) -> Result<OsString, NotOnThisSystem> {
        let folder = match self {
            Self::Branches => "refs/heads/",
            Self::Remotes => "refs/remotes/",
            Self::Tags => "refs/tags/",
        };
        Ok(folder.into())
    }
}

pub(super) fn parse_branches(answer: &[u8]) -> Result<(Vec<Branch>, Vec<RefName>), Malformed> {
    let (mut branches, mut defaults) = (Vec::new(), Vec::new());
    for record in bytes::records(answer, BRANCH_FIELDS)? {
        let [name, tip, committed, summary, symref, folder, upstream, remote, at_remote, track] = record[..] else {
            return Err(Malformed("a branch"));
        };
        let reference = RefName::new(name).map_err(|_| Malformed("the name of a branch"))?;
        if !symref.is_empty() {
            if reference.as_bytes().starts_with(b"refs/remotes/") && reference.as_bytes().ends_with(b"/HEAD") {
                defaults.extend(RefName::new(symref));
            }
            continue;
        }
        branches.push(Branch {
            reference,
            tip: bytes::id(tip).ok_or(Malformed("the commit of a branch"))?,
            committed: bytes::moment(committed).0,
            summary: bytes::text(summary),
            upstream: if upstream.is_empty() { None } else { followed(remote, at_remote, track)? },
            elsewhere: if folder.is_empty() { None } else { bytes::path(folder) },
        });
    }
    Ok((branches, defaults))
}

/// None for a branch that follows another one of this repository, which Git calls the remote `.`.
fn followed(remote: &[u8], at_remote: &[u8], track: &[u8]) -> Result<Option<Upstream>, Malformed> {
    let Ok(remote) = RemoteName::new(remote) else { return Ok(None) };
    let Some(branch) = at_remote.strip_prefix(b"refs/heads/").and_then(|name| BranchName::new(name).ok()) else { return Ok(None) };
    let mut upstream = Upstream { remote, branch, exists: true, ahead: 0, behind: 0 };
    let track = track.strip_prefix(b"[").and_then(|track| track.strip_suffix(b"]")).unwrap_or(track);
    if track == b"gone" {
        upstream.exists = false;
    } else if !track.is_empty() {
        for part in track.split(|&byte| byte == b',') {
            let (word, number) = bytes::split_once(part.trim_ascii(), b' ').ok_or(Malformed("how far a branch is"))?;
            let number = bytes::number(number).ok_or(Malformed("how far a branch is"))?;
            match word {
                b"ahead" => upstream.ahead = number,
                b"behind" => upstream.behind = number,
                _ => return Err(Malformed("how far a branch is")),
            }
        }
    }
    Ok(Some(upstream))
}

pub(super) fn parse_tags(answer: &[u8]) -> Result<Vec<Tag>, Malformed> {
    let mut tags = Vec::new();
    for record in bytes::records(answer, TAG_FIELDS)? {
        let [name, kind, id, target_kind, target, subject, body] = record[..] else { return Err(Malformed("a tag")) };
        let reference = RefName::new(name).map_err(|_| Malformed("the name of a tag"))?;
        // A name such as `-x` can only be made with `update-ref`; `git tag` could not even delete it.
        let Some(name) = reference.tag() else { continue };
        let (commit, message): (Option<ObjectId>, _) = match (kind, target_kind) {
            (b"commit", _) => (bytes::id(id), None),
            (b"tag", b"commit") => {
                let message = format!("{}\n\n{}", bytes::text(subject), bytes::text(body));
                (bytes::id(target), Some(message.trim().to_owned()).filter(|message| !message.is_empty()))
            }
            // At a file, a tree or another tag: nothing that stands in the history.
            _ => continue,
        };
        let (id, commit) = bytes::id(id).zip(commit).ok_or(Malformed("the commit of a tag"))?;
        tags.push(Tag { name, id, commit, message });
    }
    Ok(tags)
}

pub(super) fn parse_names(answer: &[u8]) -> Result<Vec<TagName>, Malformed> {
    let mut names = Vec::new();
    for record in bytes::records(answer, 1)? {
        let reference = RefName::new(record[0]).map_err(|_| Malformed("the name of a tag"))?;
        names.extend(reference.tag());
    }
    Ok(names)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use proptest::prelude::*;

    use super::*;

    const ID: &str = "7c41e9a0b1c2d3e4f5061728394a5b6c7d8e9f00";

    #[test]
    fn branches_are_read() {
        let when = "60 +0100";
        let answer = format!(
            "refs/heads/main\0{ID}\0{when}\0Fold: it\0\0/w/a\nb\0refs/remotes/origin/main\0origin\0refs/heads/main\0[ahead 1, behind 2]\0\n\
             refs/remotes/origin/HEAD\0{ID}\0{when}\0x\0refs/remotes/origin/main\0\0\0\0\0\0\n\
             refs/remotes/origin/main\0{ID}\0{when}\0x\0\0\0\0\0\0\0\n"
        );
        let (branches, defaults) = parse_branches(answer.as_bytes()).unwrap();
        assert_eq!(branches.len(), 2);
        assert_eq!(branches[0].summary, "Fold: it");
        assert_eq!(branches[0].elsewhere.as_deref(), Some(Path::new("/w/a\nb")));
        let upstream = branches[0].upstream.clone().unwrap();
        assert_eq!((upstream.exists, upstream.ahead, upstream.behind), (true, 1, 2));
        assert_eq!(defaults, [RefName::new("refs/remotes/origin/main").unwrap()]);
        assert_eq!(branches[1].upstream, None);
    }

    #[test]
    fn how_far_a_branch_is() {
        let read =
            |track: &str| followed(b"origin", b"refs/heads/x", track.as_bytes()).map(|up| up.map(|up| (up.exists, up.ahead, up.behind)));
        assert_eq!(read(""), Ok(Some((true, 0, 0))));
        assert_eq!(read("[behind 7]"), Ok(Some((true, 0, 7))));
        assert_eq!(read("[gone]"), Ok(Some((false, 0, 0))));
        assert!(read("[far 7]").is_err() && read("[ahead x]").is_err());
        assert_eq!(followed(b".", b"refs/heads/x", b""), Ok(None));
        assert_eq!(followed(b"origin", b"refs/pull/1", b""), Ok(None));
    }

    #[test]
    fn tags_are_read() {
        let other = "a".repeat(40);
        let answer = format!(
            "refs/tags/v1\0tag\0{other}\0commit\0{ID}\0One\0Body\n\0\nrefs/tags/v2\0commit\0{ID}\0\0\0Subject\0\0\n\
             refs/tags/file\0blob\0{ID}\0\0\0\0\0\nrefs/tags/-x\0commit\0{ID}\0\0\0\0\0\n"
        );
        let tags = parse_tags(answer.as_bytes()).unwrap();
        let read: Vec<_> = tags.iter().map(|tag| (tag.name.to_string(), tag.commit.as_str(), tag.message.as_deref())).collect();
        assert_eq!(read, [("v1".to_owned(), ID, Some("One\n\nBody")), ("v2".to_owned(), ID, None)]);
        assert_eq!([tags[0].id.as_str(), tags[1].id.as_str()], [other.as_str(), ID], "the tag's own id, not that of its commit");
    }

    #[test]
    fn names_of_tags_are_read() {
        let names = parse_names(b"refs/tags/v1\0\nrefs/tags/-x\0\nrefs/tags/a/b\0\n").unwrap();
        assert_eq!(names.iter().map(ToString::to_string).collect::<Vec<_>>(), ["v1", "a/b"]);
        assert!(parse_names(b"").unwrap().is_empty());
        assert!(parse_names(b"refs/tags/v1").is_err());
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(fields in proptest::collection::vec("(refs/(heads|tags)/[a-z.-]{0,3}|[0-9a-f]{40}|tag|commit|\\[ahead [0-9]{1,12}\\]|[ -~]{0,5})", 0..22), bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let text: String = fields.iter().fold(String::new(), |text, field| text + field + "\0");
            for answer in [text.as_bytes(), &bytes] {
                let _ = (parse_branches(answer), parse_tags(answer), parse_names(answer));
            }
        }
    }
}
