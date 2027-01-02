//! `CommitBox`: the box for the next commit, and the last one under it. What is decided is in `committing.rs`.

use core::pin::Pin;
use std::{sync::Arc, time::SystemTime};

use asya_for_git_core::{Event, LastCommit, Part, Pushed, Repo};
use asya_for_git_model::{Account, BranchName, ObjectId, RepoPath};
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    asking::Asking,
    committing::{self, Hooks, Known, Next, Pressed, Typed},
    desk::{self, News},
    doing, notices, open, pictures, questions, shown,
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
        #[qml_singleton]
        #[qproperty(QString, words, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, branch, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, reason, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, suggested, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, warnings, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, no_identity, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, author, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, author_picture, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, unknown_address, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, hook_lines, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, hook_runs, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, co_authors, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, waiting, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, can_amend, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, amending, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, without_hooks, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, sign_off, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, empty, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, last_summary, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, last_when, READ, NOTIFY = shown_changed)]
        type CommitBox = super::CommitBoxRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut CommitBox>);

        /// The fields get another text than what was typed: of another repository, of a commit that was undone or is changed, or none after a commit.
        #[qsignal]
        fn filled(self: Pin<&mut CommitBox>, summary: &QString, description: &QString);

        /// Another repository or worktree is open, or none: what was typed beside the box and not added is not for this one.
        #[qsignal]
        fn another(self: Pin<&mut CommitBox>);

        /// Has `filled` told again, for fields that are made now.
        #[qinvokable]
        fn fill(self: Pin<&mut CommitBox>);

        /// What stands in the fields now.
        #[qinvokable]
        fn typed(self: Pin<&mut CommitBox>, summary: &QString, description: &QString);

        /// Adds somebody written as `Name <address>`. What is wrong with it, or nothing.
        #[qinvokable]
        fn add_co_author(self: Pin<&mut CommitBox>, person: &QString) -> QString;
        #[qinvokable]
        fn remove_co_author(self: Pin<&mut CommitBox>, place: i32);

        /// Turns one of these on or off: "amend", "without-hooks", "sign-off", "empty".
        #[qinvokable]
        fn set_option(self: Pin<&mut CommitBox>, name: &QString, is_on: bool);

        /// Makes the commit, or goes on with what waits. `hidden`: how many chosen files the filter hides.
        #[qinvokable]
        fn commit(self: Pin<&mut CommitBox>, hidden: i32);

        /// Gives up what waits, after a question.
        #[qinvokable]
        fn give_up(self: &CommitBox);

        /// Undoes the last commit, after a question.
        #[qinvokable]
        fn undo(self: &CommitBox);
    }

    impl cxx_qt::Threading for CommitBox {}
    impl cxx_qt::Initialize for CommitBox {}
}

/// Behind [`qobject::CommitBox`].
#[derive(Default)]
#[allow(clippy::struct_excessive_bools, reason = "each is a state of its own that the interface asks for")]
pub struct CommitBoxRust {
    words: QString,
    branch: QString,
    /// Why the button can't be pressed. Empty if it can.
    reason: QString,
    suggested: QString,
    warnings: QStringList,
    no_identity: bool,
    author: QString,
    /// For `Avatar.picture`.
    author_picture: QString,
    /// The service does not know the address the commits are made with.
    unknown_address: bool,
    /// What the hooks say while the commit is made, or said when it was not made.
    hook_lines: QStringList,
    hook_runs: bool,
    co_authors: QStringList,
    waiting: bool,
    can_amend: bool,
    amending: bool,
    without_hooks: bool,
    sign_off: bool,
    empty: bool,
    /// Of the last commit if it can be undone; empty otherwise.
    last_summary: QString,
    last_when: QString,

    /// What the box is for. For a moment after a switch it is still another one than what is open.
    repo: Option<Repo>,
    of: Option<open::Spot>,
    held: Typed,
    /// What stood in the fields when the last commit began to be changed.
    amended: Typed,
    known: Known,
    /// The files are looked at before the commit is made: another press counts for nothing.
    looking: bool,
    /// The commit that is being made, or goes on.
    sending: Option<Typed>,
    last: Option<LastCommit>,
    /// The branch at the remote whose rules were asked for. The core keeps them.
    ruled: Option<BranchName>,
    identity: Option<(String, String)>,
    asked_identity: bool,
    asking_known: Asking,
    asking_last: Asking,
    asking_rules: Asking,
    asking_identity: Asking,
    asking_picture: Asking,
    hooks: Hooks,
    /// Their last words when it was not made.
    last_words: Vec<String>,
}

/// Whoever is signed in at the service of the open repository.
fn account() -> Option<Account> {
    let id = open::repo()?.account()?;
    open::core()?.accounts().into_iter().find(|account| account.id == id)
}

impl qobject::CommitBox {
    /// Another repository or worktree, or none.
    fn go(mut self: Pin<&mut Self>) {
        let repo = open::repo();
        let of = repo.as_ref().map(open::Spot::of);
        if self.of == of {
            // It can have been closed and opened again.
            self.as_mut().rust_mut().repo = repo;
            return;
        }
        if self.held.amends.is_some() {
            let known = self.sending.clone().unwrap_or_else(|| self.amended.clone());
            self.as_mut().end_amending(&known);
        }
        {
            let mut object = self.as_mut().rust_mut();
            (object.repo, object.of) = (repo, of);
            (object.held, object.known, object.last) = (Typed::default(), Known::default(), None);
            (object.looking, object.sending) = (false, None);
            (object.ruled, object.identity, object.asked_identity) = (None, None, false);
            object.asking_known.forget();
            object.asking_last.forget();
            object.asking_rules.forget();
            object.asking_identity.forget();
            object.asking_picture.forget();
            object.hooks = Hooks::default();
        }
        self.as_mut().another();
        self.as_mut().take_draft();
        self.as_mut().fill();
        self.as_mut().ask_last();
        self.as_mut().ask_identity();
        self.as_mut().look_again();
        self.ask_known();
    }

    /// The repository of this box, if it is still the one that is open: what was typed and chosen for one is never done in another.
    fn here(&self) -> Option<Repo> {
        self.repo.clone().filter(open::is_here)
    }

    /// The same for its kept message: a repository that went to another worktree has the draft of that one.
    fn kept(&self) -> Option<&Repo> {
        self.repo.as_ref().filter(|repo| self.of == Some(open::Spot::of(repo)))
    }

    /// Shows the kept message, if it is another than what is held. Nothing typed is lost by it: that is kept at once.
    fn take_draft(mut self: Pin<&mut Self>) {
        let Some(kept) = self.kept().map(Repo::draft) else { return };
        if self.as_mut().rust_mut().held.take(kept) {
            self.fill();
        }
    }

    fn fill(self: Pin<&mut Self>) {
        let (summary, description) = (QString::from(&self.held.summary), QString::from(&self.held.description));
        self.filled(&summary, &description);
    }

    /// Asks what goes into the commit. It is counted beside Qt's thread: there can be very many files.
    fn ask_known(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else { return };
        let thread = self.qt_thread();
        let question = async move { tokio::task::spawn_blocking(move || committing::known(&repo)).await };
        self.as_mut().rust_mut().asking_known.ask(thread, question, |mut object, known| {
            // It fails only if the app ends.
            let Ok(known) = known else { return };
            object.as_mut().rust_mut().known = known;
            // They are asked for once another branch is checked out, or this one is called otherwise at the remote.
            if open::repo().and_then(|repo| repo.branch_at_remote()) != object.ruled {
                object.as_mut().ask_rules();
            }
            object.as_mut().look_at_amending();
            object.look_again();
        });
    }

    fn ask_last(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else { return };
        let thread = self.qt_thread();
        self.as_mut().rust_mut().asking_last.ask(thread, async move { repo.last_commit().await }, |mut object, last| {
            match last {
                Ok(last) => object.as_mut().rust_mut().last = last,
                // What was known stays. If it is another one by now, the core neither changes nor undoes it.
                Err(failure) => {
                    tracing::warn!(%failure, "the last commit could not be read");
                    return;
                }
            }
            object.as_mut().look_at_amending();
            object.look_again();
        });
    }

    fn ask_identity(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else { return };
        let thread = self.qt_thread();
        self.as_mut().rust_mut().asking_identity.ask(thread, async move { repo.identity().await }, |mut object, identity| {
            if let Ok(identity) = identity {
                let mut object = object.as_mut().rust_mut();
                object.identity = identity.name.zip(identity.email).map(|(name, email)| (name.value, email.value));
                object.asked_identity = true;
            }
            object.as_mut().ask_picture();
            object.look_again();
        });
    }

    /// The picture of the user at the service. Another address has none: it may be somebody else's.
    fn ask_picture(mut self: Pin<&mut Self>) {
        let Some((email, account, core)) = self.identity.as_ref().and_then(|(_, email)| Some((email.clone(), account()?, open::core()?)))
        else {
            return;
        };
        if !pictures::of(&email).is_empty() || committing::unknown_address(&email, Some(&account)).is_some() {
            return;
        }
        let Some(address) = account.avatar else { return };
        let thread = self.qt_thread();
        let question = async move { core.picture(&account.id, &address).await.map(|picture| pictures::give(&email, &picture.bytes)) };
        self.as_mut().rust_mut().asking_picture.ask(thread, question, |object, picture| match picture {
            Ok(_) => object.look_again(),
            Err(failure) => tracing::debug!(%failure, "the picture of the author did not come"),
        });
    }

    /// Asks for the rules of the branch, also again when anything of the service may be new: the network is back, somebody signed in, a push was refused. The core
    /// goes to the service only if what it has is not fresh.
    fn ask_rules(mut self: Pin<&mut Self>) {
        let Some(repo) = open::repo() else { return };
        self.as_mut().rust_mut().ruled = repo.branch_at_remote();
        let thread = self.qt_thread();
        self.as_mut().rust_mut().asking_rules.ask(thread, async move { repo.rules().await }, |object, rules| match rules {
            Ok(_) => object.look_again(),
            // Without a sign-in, or offline, there is nothing new to warn of.
            Err(failure) => tracing::debug!(%failure, "the rules of the branch are not known"),
        });
    }

    fn look_again(mut self: Pin<&mut Self>) {
        let repo = open::repo();
        self.as_mut().rust_mut().known.runs = repo.as_ref().is_some_and(|repo| repo.running().is_some());
        {
            let mut object = self.as_mut().rust_mut();
            let button = committing::button(&object.known, &object.held);
            let has_identity = !object.asked_identity || object.identity.is_some();
            let email = object.identity.as_ref().map(|(_, email)| email.clone()).unwrap_or_default();
            let unknown = if email.is_empty() { None } else { committing::unknown_address(&email, account().as_ref()) };
            let says_length = desk::settings().commits.warn_of_long_summary;
            let ruled = repo.as_ref().and_then(|repo| Some((repo.branch_at_remote()?.to_string(), repo.known_rules()?)));
            let ruled = ruled.as_ref().map(|(branch, rules)| (branch.as_str(), rules));
            let mut warnings = committing::warnings(&object.held, ruled, has_identity, says_length);
            object.unknown_address = unknown.is_some();
            warnings.extend(unknown);
            object.author_picture = QString::from(&pictures::of(&email));
            object.hook_runs = object.hooks == Hooks::Run;
            let hooks = object.hooks;
            let said = repo.as_ref().filter(|repo| hooks.are_shown(repo.running().is_some())).map(Repo::hook_lines).unwrap_or_default();
            object.hook_lines = texts(said.iter().map(String::as_str));
            object.words = QString::from(&button.words);
            object.branch = QString::from(&button.branch);
            object.reason = QString::from(&button.reason);
            object.suggested = QString::from(&committing::suggested(object.known.only.as_ref().filter(|_| object.held.amends.is_none())));
            object.warnings = texts(warnings.iter().map(String::as_str));
            object.no_identity = !has_identity;
            object.author = QString::from(object.identity.as_ref().map(|(name, _)| name.as_str()).unwrap_or_default());
            object.co_authors = texts(object.held.co_authors.iter().map(String::as_str));
            object.waiting = object.known.waits.is_some();
            object.can_amend = object.last.is_some() && object.known.waits.is_none();
            object.amending = object.held.amends.is_some();
            (object.without_hooks, object.sign_off, object.empty) = (object.held.without_hooks, object.held.sign_off, object.held.empty);
            let last = object.last.as_ref().filter(|last| last.pushed != Pushed::Yes && object.known.waits.is_none());
            let (summary, when) = last
                .map(|last| {
                    let age = SystemTime::now().duration_since(last.commit.committer.time).unwrap_or_default();
                    (shown::line(&last.commit.summary), doing::ago(age))
                })
                .unwrap_or_default();
            object.last_summary = QString::from(&summary);
            object.last_when = QString::from(&when);
        }
        self.shown_changed();
    }

    /// Keeps what is typed. While a commit is changed its own text stands in the fields, and the draft of the next one stays as it is.
    fn keep(&self) {
        if let Some(repo) = self.kept().filter(|_| self.held.amends.is_none()) {
            repo.keep_draft(self.held.draft());
        }
    }

    fn typed(mut self: Pin<&mut Self>, summary: &QString, description: &QString) {
        {
            let mut object = self.as_mut().rust_mut();
            (object.held.summary, object.held.description) = (summary.to_string(), description.to_string());
        }
        self.keep();
        self.look_again();
    }

    fn add_co_author(mut self: Pin<&mut Self>, person: &QString) -> QString {
        let person = match committing::person(&person.to_string()) {
            Ok(person) => format!("{} <{}>", person.name, person.email),
            Err(problem) => return QString::from(problem),
        };
        if !self.held.co_authors.contains(&person) {
            self.as_mut().rust_mut().held.co_authors.push(person);
            self.keep();
            self.look_again();
        }
        QString::default()
    }

    fn remove_co_author(mut self: Pin<&mut Self>, place: i32) {
        let Some(place) = usize::try_from(place).ok().filter(|place| *place < self.held.co_authors.len()) else { return };
        self.as_mut().rust_mut().held.co_authors.remove(place);
        self.keep();
        self.look_again();
    }

    fn set_option(mut self: Pin<&mut Self>, name: &QString, is_on: bool) {
        match name.to_string().as_str() {
            "amend" => return self.amend(is_on),
            "without-hooks" => self.as_mut().rust_mut().held.without_hooks = is_on,
            "sign-off" => self.as_mut().rust_mut().held.sign_off = is_on,
            "empty" => self.as_mut().rust_mut().held.empty = is_on,
            _ => return,
        }
        self.look_again();
    }

    fn amend(mut self: Pin<&mut Self>, is_on: bool) {
        if !is_on {
            let known = self.amended.clone();
            self.as_mut().end_amending(&known);
            self.look_again();
            return;
        }
        // From the menu of History it can be asked for twice; what is typed already stays.
        let Some(last) = self.last.clone().filter(|_| self.here().is_some() && self.held.amends.is_none()) else { return };
        let is_pushed = last.pushed == Pushed::Yes;
        let writes_over = desk::settings().prompts.replace_message && !self.held.draft().is_empty();
        if !is_pushed && !writes_over {
            self.begin_amending(&last.commit.id);
            return;
        }
        let Some(spot) = self.of.clone() else { return };
        let (thread, commit, asked) = (self.qt_thread(), last.commit.id, spot.clone());
        let begin = move || {
            let (commit, asked) = (commit.clone(), asked.clone());
            let _ = thread.queue(move |object| {
                if object.of.as_ref() == Some(&asked) {
                    object.begin_amending(&commit);
                }
            });
        };
        questions::ask(committing::question_of_amending(is_pushed, writes_over, begin).of(spot));
        // The box of the option shows again what is so.
        self.as_mut().shown_changed();
    }

    /// Fills the fields from the last commit, if it is still that one. The draft stays on the disk until it comes back.
    fn begin_amending(mut self: Pin<&mut Self>, commit: &ObjectId) {
        let Some(last) = self.last.clone().filter(|last| last.commit.id == *commit && self.held.amends.is_none()) else { return };
        {
            let mut object = self.as_mut().rust_mut();
            object.held.amend(&last.commit);
            object.amended = object.held.clone();
        }
        self.as_mut().fill();
        self.look_again();
    }

    /// The draft of the next commit comes back. What was typed for this one and is nowhere else is offered; `known` is not.
    fn end_amending(mut self: Pin<&mut Self>, known: &Typed) {
        if self.held.amends.is_none() {
            return;
        }
        let kept = self.kept().and_then(Repo::draft);
        let last = self.last.clone();
        let left = self.as_mut().rust_mut().held.end_amending(known, kept, last.as_ref().map(|last| &last.commit));
        self.as_mut().fill();
        if let Some(((left, repo), of)) = left.zip(self.repo.clone()).zip(self.of.clone()) {
            let thread = self.qt_thread();
            let then = move || {
                let _ = thread.queue(|mut object| {
                    object.as_mut().take_draft();
                    object.look_again();
                });
            };
            committing::offer(repo, of, left, Arc::new(then));
        }
    }

    /// The commit that is changed is not the last one any more, after a commit from elsewhere or a switch, or something waits to go on first.
    fn look_at_amending(self: Pin<&mut Self>) {
        // The commit of this box is another one afterwards as well; `ended` comes to it.
        if self.held.amends.is_none() || self.sending.is_some() {
            return;
        }
        let is_last = self.last.as_ref().is_some_and(|last| Some(&last.commit.id) == self.held.amends.as_ref());
        if !is_last || self.known.waits.is_some() {
            let known = self.amended.clone();
            self.end_amending(&known);
        }
    }

    fn commit(self: Pin<&mut Self>, hidden: i32) {
        if !self.reason.is_empty() || self.looking || self.sending.is_some() {
            return;
        }
        let Some(repo) = self.here().filter(|repo| repo.running().is_none()) else { return };
        if self.known.waits.is_some() {
            let (thread, held, spot) = (self.qt_thread(), self.held.clone(), self.of.clone());
            let sent = held.clone();
            self.begin(held.clone());
            committing::go_on(repo, &held, move |is_done| {
                let _ = thread.queue(move |object| object.ended(spot.as_ref(), &sent, is_done));
            });
            return;
        }
        let hidden = usize::try_from(hidden).unwrap_or_default();
        self.look_at_files(repo, if desk::settings().prompts.commit_hidden_files { hidden } else { 0 });
    }

    /// Takes what the user sees, and looks beside Qt's thread for files that the service would refuse. `hidden`: so many are to be asked about.
    fn look_at_files(mut self: Pin<&mut Self>, repo: Repo, hidden: usize) {
        self.as_mut().rust_mut().looking = true;
        let (thread, held, known) = (self.qt_thread(), self.held.clone(), self.known.clone());
        desk::spawn(async move {
            // First of all: what comes after it is not what was there at the press.
            let asked = repo.clone();
            // In a task of its own, as the look below: one that falls over does not take the button with it.
            let seen = tokio::spawn(async move { asked.seen().await }).await.ok().flatten();
            let (asked, shown) = (repo.clone(), known.clone());
            let look = move || (committing::known(&asked).on_screen() == shown.on_screen(), committing::too_large(&asked, &shown));
            let looked = match tokio::task::spawn_blocking(look).await {
                Ok((is_same, large)) => Ok((is_same, committing::without_kept(&repo, large).await)),
                Err(error) => Err(error),
            };
            let _ = thread.queue(move |mut object| {
                // Whatever came of it, the button works again. After another repository has come nothing is looked for any more.
                if !std::mem::take(&mut object.as_mut().rust_mut().looking) || !open::is_here(&repo) {
                    return;
                }
                match (seen, looked) {
                    (Some(seen), Ok((true, large))) => {
                        object.go_on_to_commit(repo, Pressed { held, only: known.only, seen }, hidden, large);
                    }
                    (Some(_), Ok((false, _))) => {
                        notices::trouble(committing::NOT_MADE, committing::CHANGED);
                        object.ask_known();
                    }
                    (None, _) | (_, Err(_)) => notices::trouble(committing::NOT_MADE, committing::NOT_READ),
                }
            });
        });
    }

    /// Asks what is still to be asked, and then makes the commit of what was seen at the press. If that is another by then, the core makes none.
    fn go_on_to_commit(self: Pin<&mut Self>, repo: Repo, pressed: Pressed, hidden: usize, large: Vec<RepoPath>) {
        if self.sending.is_some() || !open::is_here(&repo) {
            return;
        }
        let (thread, spot) = (self.qt_thread(), open::Spot::of(&repo));
        match committing::next(&pressed.held, &self.held, hidden, large.len()) {
            Next::Stop => notices::trouble(committing::NOT_MADE, committing::MESSAGE_CHANGED),
            Next::AskHidden => {
                let go_on = move || {
                    let (repo, pressed, large) = (repo.clone(), pressed.clone(), large.clone());
                    let _ = thread.queue(move |object| object.go_on_to_commit(repo, pressed, 0, large));
                };
                questions::ask(committing::question_of_hidden(hidden, go_on).of(spot));
            }
            Next::AskLarge => {
                let here = repo.clone();
                let go_on = move || {
                    let (repo, pressed) = (repo.clone(), pressed.clone());
                    let _ = thread.queue(move |object| object.go_on_to_commit(repo, pressed, 0, Vec::new()));
                };
                questions::ask(committing::question_of_large(&here, &large, go_on).of(spot));
            }
            Next::Commit => {
                let (command, sent, of) = (committing::command(&pressed), pressed.held, self.of.clone());
                self.begin(sent.clone());
                // What runs in the background by itself gives way to it, so it never waits for the network.
                doing::run_then(repo, command, move |is_done| {
                    let _ = thread.queue(move |object| object.ended(of.as_ref(), &sent, is_done));
                });
            }
        }
    }

    fn begin(mut self: Pin<&mut Self>, sent: Typed) {
        {
            let mut object = self.as_mut().rust_mut();
            (object.sending, object.hooks) = (Some(sent), Hooks::Run);
        }
        self.look_again();
    }

    /// What was sent is in a commit, or not. The core has emptied the draft if it is, but not of what was typed since. After another repository has come it
    /// is not about this box any more.
    fn ended(mut self: Pin<&mut Self>, of: Option<&open::Spot>, sent: &Typed, is_done: bool) {
        if self.of.as_ref() != of {
            return;
        }
        let words = self.repo.as_ref().map(Repo::hook_lines).unwrap_or_default();
        {
            let mut object = self.as_mut().rust_mut();
            object.sending = None;
            if object.hooks == Hooks::Run {
                object.last_words = words;
            }
            object.hooks = object.hooks.ended(is_done);
            if is_done {
                // The next commit runs its hooks again.
                (object.held.without_hooks, object.held.empty) = (false, false);
            }
        }
        if is_done && sent.amends.is_some() {
            self.as_mut().end_amending(sent);
        } else {
            self.as_mut().look_at_amending();
        }
        self.as_mut().take_draft();
        self.look_again();
    }

    fn give_up(&self) {
        committing::give_up();
    }

    fn undo(&self) {
        if let (Some(repo), Some(last)) = (self.here(), self.last.as_ref().filter(|last| last.pushed != Pushed::Yes)) {
            committing::undo(repo, &last.commit);
        }
    }
}

impl cxx_qt::Initialize for qobject::CommitBox {
    fn initialize(self: Pin<&mut Self>) {
        desk::news().listen(self.qt_thread(), |object, news| {
            match news {
                News::Repository => object.go(),
                // Whether a long summary is told is a setting.
                News::Look => object.look_again(),
                _ => {}
            }
        });
        open::events().listen(self.qt_thread(), |mut object, event| match event {
            Event::Changed(id, Part::Status) if open::is_open(id) => object.ask_known(),
            Event::Changed(id, Part::Refs) if open::is_open(id) => {
                object.as_mut().ask_last();
                object.ask_known();
            }
            Event::Changed(id, Part::Settings) if open::is_open(id) => {
                // A remote can have come or gone, and then the last commit is pushed or not.
                object.as_mut().ask_last();
                object.as_mut().ask_identity();
                object.ask_rules();
            }
            Event::Changed(id, Part::Service) if open::is_open(id) => object.ask_rules(),
            Event::Running(id) if open::is_open(id) => {
                // An undone commit gives its message back as the draft, and what went on has taken it.
                let is_idle = open::repo().is_some_and(|repo| repo.running().is_none());
                let hooks = object.hooks.heard(&open::repo().map(|repo| repo.hook_lines()).unwrap_or_default(), &object.last_words);
                object.as_mut().rust_mut().hooks = hooks;
                if is_idle {
                    object.as_mut().take_draft();
                }
                object.look_again();
            }
            Event::Accounts => {
                object.as_mut().ask_picture();
                object.as_mut().ask_rules();
                object.look_again();
            }
            _ => {}
        });
        self.go();
    }
}
