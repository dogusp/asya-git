//! The tags that were made here and are not at the remote yet (docs/DESIGN.md §3). Git does not know which these are, so the app remembers them for
//! each repository, each with what it stands for: one that was made again elsewhere under the same name is not the app's to send. One goes along with the
//! next push of a branch that has its commit, as with `git push --follow-tags`: a tag brings its commits to the remote, and those of another branch may be
//! private. While nothing else is to be sent, the button for the remote offers those that wait, and says how many commits would come along that this remote
//! does not have. What another remote has is no less private.

use std::sync::{Arc, Mutex, PoisonError};

use asya_for_git_core::{Command, Repo};
use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, RemoteName, RepositoryId, Tag, TagName};
use asya_for_git_store::{NewTag, SavedRepository};

use crate::{
    desk::{self, News},
    doing::{self, commits},
    notices::{self, Act, Banner, Kind},
    open::Spot,
    questions::{self, Question},
};

/// Those of this repository that wait to be sent, the oldest first. One can be gone meanwhile, when it was deleted elsewhere.
pub(crate) fn waiting(repo: &Repo) -> Vec<TagName> {
    desk::state().repository(repo.id()).map(|saved| saved.new_tags().map(|tag| tag.name.clone()).collect()).unwrap_or_default()
}

/// What those that wait stand for.
fn ids(repo: &Repo) -> Vec<ObjectId> {
    desk::state().repository(repo.id()).map(|saved| saved.new_tags().map(|tag| tag.id.clone()).collect()).unwrap_or_default()
}

/// What is counted: the commits that these tags bring along to this remote, which does not have them.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Asked {
    of: RepositoryId,
    remote: RemoteName,
    tags: Vec<ObjectId>,
}

impl Asked {
    /// None while the remote is not known, or if no tag waits.
    fn now(repo: &Repo) -> Option<Self> {
        let asked = Self { of: repo.id(), remote: remote(repo)?, tags: ids(repo) };
        Some(asked).filter(|asked| !asked.tags.is_empty())
    }
}

/// As it was counted last, for the button, which can't wait for Git.
static ALONG: Mutex<Option<(Asked, usize)>> = Mutex::new(None);

fn counted(asked: &Asked) -> Option<usize> {
    let along = ALONG.lock().unwrap_or_else(PoisonError::into_inner);
    along.as_ref().filter(|(of, _)| of == asked).map(|(_, commits)| *commits)
}

/// How many commits come along with the tags that wait and are not at the remote of the button. 0 as long as that is not known: [`push`] counts again before
/// anything goes.
pub(crate) fn commits_along(repo: &Repo) -> usize {
    Asked::now(repo).and_then(|asked| counted(&asked)).unwrap_or_default()
}

/// Counts them again, after the tags or the branches have changed.
pub(crate) fn count(repo: Repo) {
    let Some(asked) = Asked::now(&repo) else { return };
    desk::spawn(async move {
        let commits = repo.count_beyond(&asked.remote, &asked.tags).await;
        match commits {
            Ok(commits) => {
                let now = Some((asked, commits));
                let before = std::mem::replace(&mut *ALONG.lock().unwrap_or_else(PoisonError::into_inner), now.clone());
                if before != now {
                    desk::news().tell(&News::Tags);
                }
            }
            Err(failure) => tracing::warn!(?failure.kind, "what comes along with the tags could not be counted"),
        }
    });
}

/// Counts only what was never counted: with another branch another remote can be meant, which is known only once the status was read.
pub(crate) fn count_if_new(repo: Repo) {
    if Asked::now(&repo).is_some_and(|asked| counted(&asked).is_none()) {
        count(repo);
    }
}

fn change(repo: &Repo, change: impl FnOnce(&mut SavedRepository)) {
    desk::change_state(|state| {
        if let Some(saved) = state.repository_mut(repo.id()) {
            change(saved);
        }
    });
    desk::news().tell(&News::Tags);
}

fn remembers(repo: &Repo) -> bool {
    desk::state().repository(repo.id()).is_some_and(SavedRepository::remembers_tags)
}

/// Where a command sends a branch, and the tags that stand in its history behind it.
#[derive(Debug)]
pub(crate) struct Goes {
    to: RemoteName,
    branch: BranchName,
    /// Its newest commit.
    tip: ObjectId,
}

/// It is asked before the command runs: afterwards another branch can be checked out, and this one can have commits that were not sent. None if no branch is sent, or if
/// nobody knows yet where to: the tags wait then.
pub(crate) async fn goes_to(repo: &Repo, command: &Command) -> Option<Goes> {
    let branch = branch_of(command).filter(|_| remembers(repo))?.clone();
    let to = if let Command::Publish(remote, _) = command { remote.clone() } else { remote(repo)? };
    match repo.tip_of(&branch).await {
        Ok(tip) => tip.map(|tip| Goes { to, branch, tip }),
        Err(failure) => {
            tracing::warn!(?failure.kind, "the branch of the tags could not be read");
            None
        }
    }
}

/// This command was done here: remembers what it means for the tags, and gives what has to follow it. After a push that is sending those that wait and that
/// stand in the history of what was sent.
pub(crate) async fn after(repo: &Repo, command: &Command, goes: Option<Goes>) -> Option<Command> {
    let (there, reached) = match concern(command, goes.is_some(), remembers(repo)) {
        Concern::None => return None,
        Concern::Names => (Vec::new(), Vec::new()),
        Concern::All => match look(repo, goes.as_ref()).await {
            Ok(known) => known,
            Err(failure) => {
                if let Command::CreateTag { name, .. } = command {
                    // Nobody would remember it, and the user counts on the next push.
                    notices::failed(&not_remembered(name), &failure, &[]);
                } else {
                    // They wait on, and the button says so.
                    tracing::warn!(?failure.kind, "the tags could not be read");
                }
                return None;
            }
        },
    };
    let mut follows = None;
    change(repo, |saved| follows = settle(saved, command, goes.map(|goes| goes.to), &there, &reached));
    follows
}

fn not_remembered(name: &TagName) -> String {
    format!(
        "The tag {name} was created, but it does not go along with the next push. Use \u{201c}Push the tag\u{201d} in the menu of its commit."
    )
}

/// The tags of the repository, and the names of those in the history of the branch that was sent.
async fn look(repo: &Repo, goes: Option<&Goes>) -> Result<(Vec<Tag>, Vec<TagName>), Failure> {
    let Some(goes) = goes else { return Ok((repo.tags().await?, Vec::new())) };
    let mut reached = repo.tags_in(&goes.tip).await?;
    // It was changed since it was looked at, and maybe already before it was sent: an amended commit never went. What both have was surely sent.
    match repo.tip_of(&goes.branch).await? {
        Some(now) if now == goes.tip => {}
        Some(now) => {
            let now = repo.tags_in(&now).await?;
            reached.retain(|tag| now.contains(tag));
        }
        None => reached.clear(),
    }
    Ok((repo.tags().await?, reached))
}

/// The branch that this command sends.
const fn branch_of(command: &Command) -> Option<&BranchName> {
    match command {
        Command::Push { branch, .. } | Command::ForcePush { branch, .. } | Command::Publish(_, branch) => Some(branch),
        _ => None,
    }
}

/// What has to be known to settle a command.
#[derive(Debug, PartialEq, Eq)]
enum Concern {
    /// It is not about the tags.
    None,
    /// The names it has.
    Names,
    /// What the tags of the repository stand for now.
    All,
}

const fn concern(command: &Command, is_push: bool, remembers: bool) -> Concern {
    match command {
        Command::CreateTag { .. } => Concern::All,
        Command::DeleteTag(..) | Command::PushTags { .. } if remembers => Concern::Names,
        Command::TakeBack(_) if remembers => Concern::All,
        _ if is_push && remembers => Concern::All,
        _ => Concern::None,
    }
}

/// Changes what is remembered after a command that was done. `there` are the tags of the repository as they are now, and `reached` those in the history of what was sent.
fn settle(saved: &mut SavedRepository, command: &Command, to: Option<RemoteName>, there: &[Tag], reached: &[TagName]) -> Option<Command> {
    match command {
        Command::CreateTag { name, .. } => {
            if let Some(tag) = there.iter().find(|tag| tag.name == *name) {
                saved.note_tag(name.clone(), tag.id.clone());
            }
        }
        Command::DeleteTag(name, _) => saved.tag_deleted(name),
        Command::PushTags { tags, .. } => saved.forget_tags(tags),
        Command::TakeBack(_) => saved.look_at_tags(|new| is_there(new, there)),
        // Who sent the branch without the hooks does not want them for its tags either.
        _ => {
            let hooks = !matches!(command, Command::Push { without_hooks: true, .. });
            return sending(saved, to?, hooks, there, |tag| reached.contains(tag));
        }
    }
    None
}

/// Whether the tag is still the one that was made here.
fn is_there(new: &NewTag, there: &[Tag]) -> bool {
    there.iter().any(|tag| tag.name == new.name && tag.id == new.id)
}

/// What sends those that wait and that `goes` says yes to. None if there is none. One that is gone or another one now is forgotten: Git refuses all of them if
/// one is missing, and nobody asked to send the other one.
fn sending(
    saved: &mut SavedRepository,
    remote: RemoteName,
    hooks: bool,
    there: &[Tag],
    goes: impl Fn(&TagName) -> bool,
) -> Option<Command> {
    saved.forget_other_tags(|new| is_there(new, there));
    let tags: Vec<_> = saved.new_tags().map(|tag| tag.name.clone()).filter(goes).collect();
    (!tags.is_empty()).then_some(Command::PushTags { remote, tags, hooks })
}

/// Sends those that wait, without a branch.
pub(crate) fn push(repo: Repo) {
    let Some(remote) = remote(&repo) else { return };
    notices::action_begins();
    desk::spawn(async move {
        let Some(there) = read(&repo).await else { return };
        let mut command = None;
        change(&repo, |saved| command = sending(saved, remote, true, &there, |_| true));
        let Some(command) = command else {
            return notices::show(Banner::new(Kind::Info, "The new tags are gone from this repository, so nothing was pushed."));
        };
        offer(repo, command, &there, None).await;
    });
}

const NOT_PUSHED: &str = "The tags were not pushed.";

/// The tags of the repository. If they can't be read, that is told.
async fn read(repo: &Repo) -> Option<Vec<Tag>> {
    match repo.tags().await {
        Ok(there) => Some(there),
        Err(failure) => {
            notices::failed(NOT_PUSHED, &failure, &[]);
            None
        }
    }
}

/// What the user said yes to: what the tags stood for, and how many commits came along.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Agreed {
    tags: Vec<ObjectId>,
    commits: usize,
}

#[derive(Debug, PartialEq, Eq)]
enum Next {
    Send,
    Ask,
    /// These are not the tags that the user was asked about.
    Changed,
}

/// Commits that come along can be of a branch that is private, so the user is asked first. `tags` are what they stand for now.
fn next(agreed: Option<&Agreed>, tags: &[ObjectId], commits: usize) -> Next {
    match agreed {
        Some(agreed) if agreed.tags != tags => Next::Changed,
        Some(agreed) if commits <= agreed.commits => Next::Send,
        _ if commits == 0 => Next::Send,
        _ => Next::Ask,
    }
}

/// What these tags stand for. None if one is gone.
fn stand_for(tags: &[TagName], there: &[Tag]) -> Option<Vec<ObjectId>> {
    tags.iter().map(|name| there.iter().find(|tag| tag.name == *name).map(|tag| tag.id.clone())).collect()
}

/// Sends these tags, after a question if the remote gets commits with them that it does not have. `agreed`: the user was asked already.
async fn offer(repo: Repo, command: Command, there: &[Tag], agreed: Option<Agreed>) {
    let Command::PushTags { remote, tags, .. } = &command else { return };
    let changed = || notices::show(Banner::new(Kind::Info, "The tags have changed in the meantime, so nothing was pushed."));
    let Some(stand) = stand_for(tags, there) else { return changed() };
    let commits = match repo.count_beyond(remote, &stand).await {
        Ok(commits) => commits,
        Err(failure) => return notices::failed(NOT_PUSHED, &failure, &[]),
    };
    match next(agreed.as_ref(), &stand, commits) {
        Next::Send => doing::run_in(repo, command),
        Next::Ask => questions::ask(question(&repo, &command, remote, tags, Agreed { tags: stand, commits })),
        Next::Changed => changed(),
    }
}

/// Whether these tags may bring so many commits along. It can stand open for long, so all is looked at again after the answer.
fn question(repo: &Repo, command: &Command, remote: &RemoteName, tags: &[TagName], agreed: Agreed) -> Question {
    let (title, text) = words_along(tags.len(), agreed.commits, remote);
    let (again, command) = (repo.clone(), command.clone());
    let yes = move || {
        let (repo, command, agreed) = (again.clone(), command.clone(), agreed.clone());
        notices::action_begins();
        desk::spawn(async move {
            if let Some(there) = read(&repo).await {
                offer(repo, command, &there, Some(agreed)).await;
            }
        });
    };
    let question = Question::new(title, text).about(tags.iter().map(ToString::to_string)).way("Push", yes);
    let waiting = waiting(repo);
    let question = if tags.iter().all(|tag| waiting.contains(tag)) {
        let (words, keep) = kept_here(repo, tags.to_vec());
        question.way(words, move || keep())
    } else {
        // One from elsewhere is sent only when the user says so each time. "Cancel" is enough.
        question
    };
    question.of(Spot::of(repo))
}

fn words_along(tags: usize, along: usize, remote: &RemoteName) -> (String, String) {
    let (these, stand) = if tags == 1 { ("the tag", "The tag stands") } else { ("the tags", "These tags stand") };
    let commits = commits(along);
    let (are, them) = if along == 1 { ("is", "it") } else { ("are", "them") };
    let text = format!(
        "{stand} at work that is on no branch of {remote} yet: {commits} {are} sent too. Everybody who may read {remote} can see {them} then."
    );
    (format!("Push {commits} with {these}?"), text)
}

/// The way out of a refusal, for its dialog: the remote will say no to these tags each time, and they would stand on the button for ever.
pub(crate) fn way_out(repo: &Repo, command: &Command, kind: &FailureKind) -> Option<(&'static str, Act)> {
    let tags = refused(&waiting(repo), command, kind);
    if tags.is_empty() { None } else { Some(kept_here(repo, tags)) }
}

/// A button that keeps these tags here: what it says and what it does.
fn kept_here(repo: &Repo, tags: Vec<TagName>) -> (&'static str, Act) {
    let (words, told) = if tags.len() == 1 {
        ("Do not send it", "The tag is not sent any more. It is only here.")
    } else {
        ("Do not send them", "The tags are not sent any more. They are only here.")
    };
    let repo = repo.clone();
    let act = move || {
        change(&repo, |saved| saved.forget_tags(&tags));
        notices::show(Banner::new(Kind::Done, told));
    };
    (words, Arc::new(act))
}

/// Those that wait and that the remote, or a hook before it, does not take. None if it did not come to that, as without a network.
fn refused(waiting: &[TagName], command: &Command, kind: &FailureKind) -> Vec<TagName> {
    use FailureKind as K;
    let Command::PushTags { tags, .. } = command else { return Vec::new() };
    let is_refusal = matches!(
        kind,
        K::NoPermission
            | K::RefusedByRule(_)
            | K::SecretFound(_)
            | K::FileTooLarge(_)
            | K::Hook(_)
            | K::Exists(_)
            | K::BehindRemote
            | K::LeaseLost
            // Whatever it was, it can be the same the next time.
            | K::Unknown
    );
    if !is_refusal {
        return Vec::new();
    }
    let tags: Vec<_> = tags.iter().filter(|tag| waiting.contains(tag)).cloned().collect();
    // Only this one is at the remote as another one.
    let named: Vec<_> = tags.iter().filter(|tag| matches!(kind, K::Exists(name) if *name == tag.to_string())).cloned().collect();
    if named.is_empty() { tags } else { named }
}

/// Sends this one, which can have been made anywhere. One that is at the remote already changes nothing there.
pub(crate) fn push_one(repo: Repo, tag: TagName) {
    let Some(remote) = remote(&repo) else { return };
    notices::action_begins();
    desk::spawn(async move {
        if let Some(there) = read(&repo).await {
            offer(repo, Command::PushTags { remote, tags: vec![tag], hooks: true }, &there, None).await;
        }
    });
}

/// The remote that tags go to, which is that of the button. None while nothing is known of the repository yet: a guess could send them to another one.
pub(crate) fn remote(repo: &Repo) -> Option<RemoteName> {
    repo.remote().map(|remote| remote.name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use asya_for_git_model::{BranchName, ObjectId};
    use asya_for_git_store::State;

    use super::*;

    fn tag(name: &str) -> TagName {
        TagName::new(name).unwrap()
    }

    fn remote(name: &str) -> RemoteName {
        RemoteName::new(name).unwrap()
    }

    /// A tag as the repository has it: at the commit and with the id that this digit makes.
    fn there(name: &str, digit: &str) -> Tag {
        let id = ObjectId::parse(&digit.repeat(40)).unwrap();
        Tag { name: tag(name), id: id.clone(), commit: id, message: None }
    }

    /// The branch that was sent has all of them.
    fn settled(saved: &mut SavedRepository, command: &Command, to: Option<RemoteName>, there: &[Tag]) -> Option<Command> {
        let reached: Vec<_> = there.iter().map(|tag| tag.name.clone()).collect();
        settle(saved, command, to, there, &reached)
    }

    fn create(name: &str) -> Command {
        Command::CreateTag { name: tag(name), at: ObjectId::parse(&"1".repeat(40)).unwrap(), message: None }
    }

    fn push_of(without_hooks: bool) -> Command {
        Command::Push { branch: BranchName::new("bow").unwrap(), without_hooks }
    }

    fn sends(tags: &[&str], hooks: bool) -> Command {
        Command::PushTags { remote: remote("fork"), tags: tags.iter().map(|name| tag(name)).collect(), hooks }
    }

    /// What is remembered of one repository in which these tags were made, and `check` with it.
    fn with(made: &[Tag], check: impl FnOnce(&mut SavedRepository)) {
        let mut state = State::default();
        let id = state.add_repository(Path::new("/harbour"));
        let saved = state.repository_mut(id).unwrap();
        for tag in made {
            assert_eq!(settled(saved, &create(&tag.name.to_string()), None, made), None);
        }
        check(saved);
    }

    fn names(saved: &SavedRepository) -> Vec<String> {
        saved.new_tags().map(|tag| tag.name.to_string()).collect()
    }

    #[test]
    fn a_push_is_followed_by_the_new_tags_and_sending_them_forgets_them() {
        let all = [there("v1", "1"), there("v2", "2")];
        with(&all, |saved| {
            let follows = settled(saved, &push_of(false), Some(remote("fork")), &all).unwrap();
            assert_eq!(follows, sends(&["v1", "v2"], true));
            // It is not settled before it was done: after a failure they wait on.
            assert_eq!(names(saved), ["v1", "v2"]);
            assert_eq!(settled(saved, &follows, None, &[]), None);
            assert!(names(saved).is_empty());
            assert_eq!(settled(saved, &push_of(false), Some(remote("fork")), &all), None);
        });
    }

    /// Its commits may be private, and nobody pushed them.
    #[test]
    fn a_tag_on_another_branch_waits_until_that_is_pushed_or_it_is_sent_by_itself() {
        let all = [there("v1", "1"), there("private", "2")];
        with(&all, |saved| {
            let to = || Some(remote("fork"));
            let follows = settle(saved, &push_of(false), to(), &all, &[tag("v1"), tag("old")]).unwrap();
            assert_eq!(follows, sends(&["v1"], true));
            settle(saved, &follows, None, &[], &[]);
            assert_eq!(names(saved), ["private"]);
            assert_eq!(settle(saved, &push_of(false), to(), &all, &[tag("v1")]), None);
            assert_eq!(names(saved), ["private"], "it waits on");
            assert_eq!(sending(saved, remote("fork"), true, &all, |_| true), Some(sends(&["private"], true)));
        });
    }

    #[test]
    fn the_branch_is_that_of_the_command() {
        let bow = BranchName::new("bow").unwrap();
        let seen = ObjectId::parse(&"1".repeat(40)).unwrap();
        let force = Command::ForcePush { branch: bow.clone(), seen };
        for command in [push_of(true), force, Command::Publish(remote("fork"), bow.clone())] {
            assert_eq!(branch_of(&command), Some(&bow), "{command:?}");
        }
        assert_eq!(branch_of(&sends(&["v1"], true)), None);
    }

    #[test]
    fn what_comes_along_is_said() {
        let (title, text) = words_along(1, 1, &remote("fork"));
        assert_eq!(title, "Push 1 commit with the tag?");
        assert!(text.starts_with("The tag stands at work") && text.contains("no branch of fork yet: 1 commit is sent too"), "{text}");
        let (title, text) = words_along(2, 3, &remote("fork"));
        assert_eq!(title, "Push 3 commits with the tags?");
        assert!(text.contains("3 commits are sent too"), "{text}");
        assert!(not_remembered(&tag("v1")).starts_with("The tag v1 was created, but"));
    }

    #[test]
    fn the_hooks_stay_off_for_the_tags() {
        let all = [there("v1", "1")];
        with(&all, |saved| {
            assert_eq!(settled(saved, &push_of(true), Some(remote("fork")), &all), Some(sends(&["v1"], false)));
            let publish = Command::Publish(remote("fork"), BranchName::new("bow").unwrap());
            assert_eq!(settled(saved, &publish, Some(remote("fork")), &all), Some(sends(&["v1"], true)));
        });
    }

    #[test]
    fn one_that_is_gone_or_another_one_now_is_not_sent() {
        with(&[there("v1", "1"), there("v2", "2"), there("v3", "3")], |saved| {
            let now = [there("v1", "1"), there("v2", "9"), there("v0", "3")];
            assert_eq!(settled(saved, &push_of(false), Some(remote("fork")), &now), Some(sends(&["v1"], true)));
            assert_eq!(names(saved), ["v1"]);
        });
    }

    #[test]
    fn a_deleted_one_waits_again_when_it_is_taken_back() {
        let all = [there("v1", "1")];
        with(&all, |saved| {
            settled(saved, &Command::DeleteTag(tag("v1"), None), None, &[]);
            assert!(names(saved).is_empty());
            assert_eq!(settled(saved, &push_of(false), Some(remote("fork")), &[]), None);
            settled(saved, &Command::TakeBack(4), None, &all);
            assert_eq!(names(saved), ["v1"]);
            settled(saved, &Command::TakeBack(5), None, &[]);
            assert!(names(saved).is_empty(), "the deletion was done once more");
        });
    }

    #[test]
    fn the_tags_are_read_only_when_they_matter() {
        let (delete, back) = (Command::DeleteTag(tag("v1"), None), Command::TakeBack(4));
        for (command, is_push, without, with) in [
            (create("v1"), false, Concern::All, Concern::All),
            (delete, false, Concern::None, Concern::Names),
            (sends(&["v1"], true), false, Concern::None, Concern::Names),
            (back, false, Concern::None, Concern::All),
            (push_of(false), true, Concern::None, Concern::All),
            (Command::PullLargeFiles, false, Concern::None, Concern::None),
        ] {
            assert_eq!((concern(&command, is_push, false), concern(&command, is_push, true)), (without, with), "{command:?}");
        }
    }

    #[test]
    fn a_refusal_offers_not_to_send_them() {
        use FailureKind as K;
        let (both, command) = ([tag("v1"), tag("v2")], sends(&["v1", "v2"], true));
        for kind in [K::NoPermission, K::RefusedByRule("No tags.".into()), K::Hook("pre-push".into()), K::Unknown] {
            assert_eq!(refused(&both, &command, &kind), both, "{kind:?}");
        }
        assert_eq!(refused(&both, &command, &K::Exists("v2".into())), [tag("v2")], "the other one can go");
        for kind in [K::Offline, K::Cancelled, K::SignIn("git.example".into()), K::ServiceTrouble(502), K::Wait(9)] {
            assert!(refused(&both, &command, &kind).is_empty(), "{kind:?}");
        }
        // One that was made elsewhere and sent from the history does not wait.
        assert!(refused(&[], &command, &K::NoPermission).is_empty());
        assert!(refused(&both, &push_of(false), &K::NoPermission).is_empty());
    }

    /// The question can stand open for long.
    #[test]
    fn only_what_was_agreed_to_is_sent_after_the_question() {
        let id = |digit: &str| ObjectId::parse(&digit.repeat(40)).unwrap();
        let (tags, others) = ([id("1"), id("2")], [id("1"), id("3")]);
        let agreed = |commits| Agreed { tags: tags.to_vec(), commits };
        assert_eq!((next(None, &tags, 0), next(None, &tags, 2)), (Next::Send, Next::Ask));
        assert_eq!((next(Some(&agreed(2)), &tags, 2), next(Some(&agreed(2)), &tags, 1)), (Next::Send, Next::Send));
        assert_eq!(next(Some(&agreed(2)), &tags, 3), Next::Ask);
        // Made again elsewhere, even with nothing to bring along.
        assert_eq!((next(Some(&agreed(2)), &others, 2), next(Some(&agreed(2)), &others, 0)), (Next::Changed, Next::Changed));
    }

    #[test]
    fn what_a_tag_stands_for_is_looked_up_by_its_name() {
        let all = [there("v1", "1"), there("v2", "2")];
        assert_eq!(stand_for(&[tag("v2"), tag("v1")], &all), Some(vec![all[1].id.clone(), all[0].id.clone()]));
        assert_eq!(stand_for(&[tag("v1"), tag("gone")], &all), None);
    }

    #[test]
    fn what_was_counted_for_one_remote_says_nothing_of_another() {
        let of = State::default().add_repository(Path::new("/harbour"));
        let asked = |to: &str| Asked { of, remote: remote(to), tags: vec![there("v1", "1").id] };
        *ALONG.lock().unwrap() = Some((asked("private"), 0));
        assert_eq!((counted(&asked("private")), counted(&asked("origin"))), (Some(0), None));
        *ALONG.lock().unwrap() = None;
    }
}
