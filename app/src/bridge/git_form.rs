//! `GitForm`: behind the small dialogs of the open repository: a new branch, another name for one, a new or moved worktree, a tag, a fork. It says
//! what is wrong while it is typed, and gives the command to the core. What is decided is in `branching.rs`.

use core::pin::Pin;
use std::path::PathBuf;

use asya_for_git_core::{Checkout, Command, ForkedFrom, Repo, Switch};
use asya_for_git_model::{BranchName, Failure, FailureKind, ObjectId, Owner, RemoteName, RemoteRepository, Revision, TagName};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};
use tokio_util::sync::CancellationToken;

use super::{repository_finder::told, values::texts};
use crate::{
    adding,
    asking::{self, Asking},
    branching,
    doing::{self, Ended},
    notices::{self, Banner, Kind as Notice},
    open, shown,
};

#[cxx_qt::bridge]
pub mod qobject {
    unsafe extern "C++" {
        include!("cxx-qt-lib/qstring.h");
        /// Text.
        type QString = cxx_qt_lib::QString;
        include!("cxx-qt-lib/qstringlist.h");
        /// Texts.
        type QStringList = cxx_qt_lib::QStringList;
    }

    #[auto_cxx_name]
    extern "RustQt" {
        #[qobject]
        #[qml_element]
        #[qproperty(QString, usual_name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, usual_folder, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, about, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, becomes, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, known, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, ready, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, busy, READ, NOTIFY = shown_changed)]
        type GitForm = super::GitFormRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut GitForm>);

        /// It is done, or a question goes on with it: the dialog can go. What came of it is told in the window. If it failed, that is told over the
        /// dialog, which stays with what was typed.
        #[qsignal]
        fn finished(self: Pin<&mut GitForm>);

        /// Begins with a "branch", "rename", "worktree", "move", "lock", "tag" or "fork". `start` is the full name of a branch, the id of a commit or the
        /// folder of a worktree; empty for what is checked out.
        #[qinvokable]
        fn begin(self: Pin<&mut GitForm>, kind: &QString, start: &QString);

        /// Looks at the name that was typed, for a fork its owner.
        #[qinvokable]
        fn check(self: Pin<&mut GitForm>, name: &QString);

        /// Does it. `goes` is for a branch: it is checked out then. `text` is the message of a tag, the reason of a lock or the
        /// owner of a fork.
        #[qinvokable]
        fn submit(self: Pin<&mut GitForm>, text: &QString, folder: &QString, goes: bool);

        /// Asks what was begun here to stop. It ends in its own orderly way.
        #[qinvokable]
        fn stop(self: &GitForm);
    }

    impl cxx_qt::Threading for GitForm {}
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Kind {
    #[default]
    Branch,
    Rename,
    Worktree,
    Move,
    Lock,
    Tag,
    Fork,
}

impl Kind {
    fn named(name: &str) -> Self {
        match name {
            "rename" => Self::Rename,
            "worktree" => Self::Worktree,
            "move" => Self::Move,
            "lock" => Self::Lock,
            "tag" => Self::Tag,
            "fork" => Self::Fork,
            _ => Self::Branch,
        }
    }
}

/// What the name that was typed comes to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Wanted {
    Branch(BranchName),
    Worktree(Checkout),
    Tag(TagName),
}

/// Behind [`qobject::GitForm`].
#[derive(Default)]
pub struct GitFormRust {
    asking: Asking,
    kind: Kind,
    /// The one that was open when the dialog opened, whatever is open later.
    repo: Option<Repo>,
    /// Where it begins.
    from: Option<Revision>,
    /// The branch that gets another name, and the worktree that moves.
    old: Option<BranchName>,
    folder: PathBuf,
    /// Names that are taken.
    taken: Vec<String>,
    owners: Vec<Owner>,
    wanted: Option<Wanted>,
    /// Ends what was begun here, and nothing else that runs in the repository.
    stop: Option<CancellationToken>,
    usual_name: QString,
    /// Where a worktree goes if nobody says otherwise.
    usual_folder: QString,
    /// A sentence on where it begins.
    about: QString,
    /// What the typed name becomes, if that is another.
    becomes: QString,
    name_problem: QString,
    problem: QString,
    /// For a tag those that exist, for a fork the owners it can be made under.
    known: QStringList,
    ready: bool,
    busy: bool,
}

/// The name of a tag that a typed one becomes.
fn tag(typed: &str, taken: &[String]) -> Result<TagName, &'static str> {
    if typed.trim().is_empty() {
        return Err("");
    }
    // The same signs are forbidden in both.
    let name = BranchName::suggested(typed).and_then(|name| TagName::new(name.to_string()).ok()).ok_or("Git takes no such name.")?;
    if taken.contains(&name.to_string()) { Err("There is a tag of this name already.") } else { Ok(name) }
}

/// The folder a worktree can go to: one that is not there yet, or has nothing in it.
fn free_folder(typed: &str) -> Result<PathBuf, String> {
    let folder = adding::folder(typed)?;
    match folder.read_dir().map(|mut entries| entries.next().is_some()) {
        Ok(true) => Err("This folder has something in it. Choose another one.".into()),
        Err(_) if folder.symlink_metadata().is_ok() => Err("This is no folder that can be used. Choose another one.".into()),
        _ => Ok(folder),
    }
}

fn no_account() -> Failure {
    Failure::with_details(FailureKind::Unknown, "Sign in to the service of this repository first: a fork is made there.")
}

/// What sends the branch to the fork: one that follows none is published there. `origin` leads to the fork then.
fn sends(branch: BranchName, follows: bool) -> Command {
    if follows { Command::Push { branch, without_hooks: false } } else { Command::Publish(RemoteName::origin(), branch) }
}

/// The commit that this is.
fn commit(repo: &Repo, from: Option<&Revision>) -> Option<ObjectId> {
    match from? {
        Revision::Object(commit) => Some(commit.clone()),
        Revision::Ref(name) => branching::row(repo, &name.to_string()).map(|row| row.tip),
        Revision::Head => repo.status()?.head.commit().cloned(),
        _ => None,
    }
}

fn begins_at(repo: &Repo, start: &str) -> String {
    match branching::revision(start) {
        Some(Revision::Ref(name)) => {
            let row = branching::row(repo, start);
            format!("It begins at {}.", row.map_or_else(|| name.to_string(), |row| row.name))
        }
        Some(Revision::Object(commit)) => format!("It begins at the commit {}.", commit.short()),
        _ => {
            repo.branch().map_or_else(|| "It begins at the commit that is checked out.".into(), |branch| format!("It begins at {branch}."))
        }
    }
}

impl qobject::GitForm {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut GitFormRust)) {
        change(&mut self.as_mut().rust_mut());
        self.shown_changed();
    }

    fn begin(mut self: Pin<&mut Self>, kind: &QString, start: &QString) {
        let (kind, start) = (Kind::named(&kind.to_string()), start.to_string());
        let Some(repo) = open::repo() else { return };
        self.as_mut().change(|object| {
            *object = GitFormRust { kind, from: branching::revision(&start), repo: Some(repo.clone()), ..GitFormRust::default() };
            match kind {
                Kind::Branch => {
                    object.taken = branching::names(&repo);
                    object.about = QString::from(&begins_at(&repo, &start));
                }
                Kind::Rename => {
                    object.taken = branching::names(&repo);
                    let row = branching::row(&repo, &start);
                    object.old = row.as_ref().and_then(|row| row.local.clone()).or_else(|| repo.branch());
                    object.usual_name = object.old.as_ref().map(|name| QString::from(&name.to_string())).unwrap_or_default();
                    object.about = QString::from("Only here: at the remote the branch keeps the name it has.");
                }
                Kind::Worktree => {
                    object.about = QString::from("A branch that is there, or the name of a new one.");
                    let name = branching::name_for_worktree(&repo, &start).map(|name| QString::from(&name.to_string()));
                    object.usual_name = name.unwrap_or_default();
                }
                Kind::Move => {
                    object.folder = PathBuf::from(&start);
                    object.usual_folder = QString::from(&start);
                    object.ready = true;
                }
                Kind::Lock => {
                    object.folder = PathBuf::from(&start);
                    object.ready = true;
                }
                Kind::Tag => {
                    object.about = QString::from(&begins_at(&repo, &start).replacen("It begins at", "It stands at", 1));
                    // A tag stands at a commit: that of now, if the branch moves on while the name is typed.
                    object.from = commit(&repo, object.from.as_ref()).map(Revision::Object);
                    if object.from.is_none() {
                        object.problem = QString::from("There is no commit that the tag could stand at.");
                    }
                }
                Kind::Fork => {
                    object.busy = true;
                    if let ForkedFrom::Repository(parent) = repo.forked_from() {
                        object.about = QString::from(&format!("This is a fork of {parent} already. The new one is made from it."));
                    }
                }
            }
        });
        match kind {
            Kind::Tag => self.read_tags(repo),
            Kind::Fork => self.read_owners(repo),
            _ => {}
        }
    }

    fn read_tags(self: Pin<&mut Self>, repo: Repo) {
        let thread = self.qt_thread();
        self.rust_mut().asking.ask(thread, async move { repo.tags().await }, |object, answer| {
            object.change(|object| match answer {
                Ok(tags) => {
                    object.taken = tags.iter().map(|tag| tag.name.to_string()).collect();
                    object.known = texts(object.taken.iter().map(String::as_str));
                }
                Err(failure) => object.problem = QString::from(&told(&failure)),
            });
        });
    }

    fn read_owners(self: Pin<&mut Self>, repo: Repo) {
        let thread = self.qt_thread();
        let question = async move {
            let (Some(core), Some(account)) = (open::core(), repo.account()) else { return Err(no_account()) };
            core.owners(&account).await
        };
        self.rust_mut().asking.ask(thread, question, |object, answer: Result<Vec<Owner>, Failure>| {
            object.change(|object| {
                object.busy = false;
                match answer {
                    Ok(owners) => {
                        object.known = owners.iter().map(|owner| QString::from(&shown::line(&owner.name))).collect();
                        object.ready = !owners.is_empty();
                        object.owners = owners;
                    }
                    Err(failure) => object.problem = QString::from(&told(&failure)),
                }
            });
        });
    }

    fn check(self: Pin<&mut Self>, name: &QString) {
        let typed = name.to_string();
        self.change(|object| {
            let Some(repo) = object.repo.clone() else { return };
            let old = object.old.as_ref().map(ToString::to_string);
            object.becomes = QString::default();
            let is_typed = |name: &str| name == typed.trim();
            let becomes = |name: &str| if is_typed(name) { String::new() } else { format!("It will be called {name}.") };
            let answer = match object.kind {
                Kind::Branch | Kind::Rename => branching::named(&typed, &object.taken, old.as_deref())
                    .map(|name| (becomes(&name.to_string()), Wanted::Branch(name)))
                    .map_err(ToOwned::to_owned),
                Kind::Tag => {
                    tag(&typed, &object.taken).map(|name| (becomes(&name.to_string()), Wanted::Tag(name))).map_err(ToOwned::to_owned)
                }
                Kind::Worktree => branching::named(&typed, &[], None).map_err(ToOwned::to_owned).and_then(|name| {
                    let folder = branching::worktree_folder(&branching::main_folder(&repo), &name.to_string());
                    object.usual_folder = QString::from(&folder.display().to_string());
                    let chosen = if let Some(Revision::Ref(chosen)) = &object.from { Some(chosen) } else { None };
                    branching::checkout(&repo, &name, chosen).map(|(checkout, words)| (words, Wanted::Worktree(checkout)))
                }),
                Kind::Move | Kind::Lock | Kind::Fork => return,
            };
            match answer {
                Ok((words, wanted)) => {
                    object.becomes = QString::from(&words);
                    object.name_problem = QString::default();
                    // The same name again changes nothing.
                    let is_old = matches!(&wanted, Wanted::Branch(name) if object.old.as_ref() == Some(name));
                    let has_place = object.kind != Kind::Tag || object.from.is_some();
                    object.ready = !is_old && has_place;
                    object.wanted = Some(wanted);
                }
                Err(problem) => {
                    object.name_problem = QString::from(&problem);
                    object.ready = false;
                    object.wanted = None;
                }
            }
        });
    }

    fn submit(self: Pin<&mut Self>, text: &QString, folder: &QString, goes: bool) {
        let Some(repo) = self.repo.clone().filter(|_| self.ready && !self.busy) else { return };
        let (text, folder) = (text.to_string(), folder.to_string());
        let wanted = self.wanted.clone();
        match (self.kind, wanted) {
            (Kind::Branch, Some(Wanted::Branch(name))) => {
                let create = Command::CreateBranch { name: name.clone(), from: self.from.clone(), follow: false, switch: None };
                let here = repo.clone();
                self.carry_out(repo, create, move || {
                    // Apart from each other, so that open changes are asked about as with every switch.
                    if goes {
                        doing::run_in(here, Command::Switch { to: Switch::Branch(name), carry: None });
                    }
                });
            }
            (Kind::Rename, Some(Wanted::Branch(to))) => {
                let Some(from) = self.old.clone() else { return };
                self.carry_out(repo, Command::RenameBranch { from, to }, || {});
            }
            (Kind::Tag, Some(Wanted::Tag(name))) => {
                let Some(at) = commit(&repo, self.from.as_ref()) else { return };
                let message = Some(text.trim().to_owned()).filter(|text| !text.is_empty());
                self.carry_out(repo, Command::CreateTag { name, at, message }, || {});
            }
            (Kind::Worktree, Some(Wanted::Worktree(checkout))) => match free_folder(&folder) {
                Ok(folder) => {
                    let (here, there) = (repo.clone(), folder.clone());
                    self.carry_out(repo, Command::AddWorktree(folder, checkout), move || {
                        // Another one may have been opened meanwhile.
                        if open::is_here(&here) {
                            open::open_worktree(here.id(), there);
                        }
                    });
                }
                Err(problem) => self.change(|object| object.problem = QString::from(&problem)),
            },
            (Kind::Move, _) => match self.place(&folder) {
                Ok(to) => {
                    let from = self.folder.clone();
                    self.carry_out(repo, Command::MoveWorktree { from, to }, || {});
                }
                Err(problem) => self.change(|object| object.problem = QString::from(&problem)),
            },
            (Kind::Lock, _) => {
                let lock = Command::LockWorktree(self.folder.clone(), Some(text.trim().to_owned()));
                self.carry_out(repo, lock, || {});
            }
            (Kind::Fork, _) => self.fork(repo, &text),
            _ => {}
        }
    }

    /// Gives the command, and is busy until it ended. `then` runs once it was done, whether or not the dialog is still there.
    fn carry_out(mut self: Pin<&mut Self>, repo: Repo, command: Command, then: impl FnOnce() + Send + 'static) {
        self.as_mut().change(|object| {
            object.busy = true;
            object.problem = QString::default();
        });
        let thread = self.qt_thread();
        let stop = doing::run_each(repo, vec![command], true, move |how| {
            if how == Ended::Done {
                then();
            }
            // Nobody waits for it if the dialog is gone.
            let _ = thread.queue(move |mut object| {
                object.as_mut().change(|object| {
                    object.busy = false;
                    object.stop = None;
                });
                if how != Ended::Failed {
                    object.finished();
                }
            });
        });
        // What comes of it arrives on this thread, so not before this.
        self.rust_mut().stop = stop;
    }

    /// Asks what runs to stop.
    fn stop(&self) {
        if let Some(stop) = &self.stop {
            stop.cancel();
        }
    }

    /// Where the worktree moves to.
    fn place(&self, typed: &str) -> Result<PathBuf, String> {
        let to = free_folder(typed)?;
        if to.starts_with(&self.folder) { Err("It can't move into itself.".into()) } else { Ok(to) }
    }

    /// Under the owner of this name. It asks the service, so the dialog waits for it.
    fn fork(mut self: Pin<&mut Self>, repo: Repo, owner: &str) {
        let Some(owner) = self.owners.iter().find(|known| shown::line(&known.name) == owner).cloned() else { return };
        self.as_mut().change(|object| {
            object.busy = true;
            object.problem = QString::default();
        });
        notices::action_begins();
        let work = move |stop: CancellationToken| async move {
            let answer = repo.fork(Some(&owner), stop).await;
            if let Ok(fork) = &answer {
                let words = format!("Forked to {}/{}. Pushing goes there from now on.", shown::line(&fork.owner), shown::line(&fork.name));
                let follows = repo.status().is_some_and(|status| status.upstream.is_some());
                let push = repo.branch().map(|branch| sends(branch, follows));
                let banner = Banner::new(Notice::Done, words);
                notices::show(match push {
                    Some(push) => banner.with_action("Push", std::sync::Arc::new(move || doing::run_in(repo.clone(), push.clone()))),
                    None => banner,
                });
            }
            answer
        };
        asking::work("Forking the repository", self.qt_thread(), work, |mut object, answer: Result<RemoteRepository, Failure>| {
            let is_done = answer.is_ok();
            object.as_mut().change(|object| {
                object.busy = false;
                if let Some(failure) = answer.err().filter(|failure| failure.kind != FailureKind::Cancelled) {
                    object.problem = QString::from(&told(&failure));
                }
            });
            if is_done {
                object.finished();
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_tag_is_mended_and_never_made_twice() {
        let taken = ["v1".to_owned()];
        assert_eq!(tag("v 2", &taken).map(|name| name.to_string()), Ok("v-2".to_owned()));
        assert_eq!([tag("v1", &taken), tag("  ", &taken)], [Err("There is a tag of this name already."), Err("")]);
    }

    #[test]
    fn a_branch_goes_to_the_fork_whether_it_follows_one_or_not() {
        let bow = BranchName::new("bow").unwrap();
        assert_eq!(sends(bow.clone(), true), Command::Push { branch: bow.clone(), without_hooks: false });
        assert_eq!(sends(bow.clone(), false), Command::Publish(RemoteName::origin(), bow));
        assert!(told(&no_account()).starts_with("Sign in to"));
    }

    #[test]
    fn a_worktree_never_goes_where_something_is() {
        let folder = tempfile::tempdir().unwrap();
        let inside = |name: &str| folder.path().join(name).display().to_string();
        assert_eq!(free_folder(&inside("new")), Ok(folder.path().join("new")));
        std::fs::write(folder.path().join("letter"), "").unwrap();
        assert!(free_folder(&inside("letter")).is_err() && free_folder(&folder.path().display().to_string()).is_err());
    }
}
