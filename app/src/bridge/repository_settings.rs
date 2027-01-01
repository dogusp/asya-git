//! `RepositorySettings`: what is set for the open repository alone: its remotes, name and email for commits here, ignored files, the account, and what
//! a fork is for.

use core::pin::Pin;

use asya_for_git_core::{Command, ConfigKey, Event, ForkedFrom, Ignored, Part, Repo, Scope};
use asya_for_git_model::{Remote, RemoteName, RepoPath};
use asya_for_git_store::ForkUse;
use cxx_qt::{CxxQtType, Threading};
use cxx_qt_lib::{QString, QStringList};

use super::values::texts;
use crate::{
    adding,
    asking::Asking,
    desk, doing, notices, open,
    questions::{self, Question},
    shown, signing,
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
        #[qproperty(QString, folder, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, remotes, READ, NOTIFY = shown_changed)]
        #[qproperty(QStringList, addresses, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, remote_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, own_identity, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, name, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, email, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, identity_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, ignore_problem, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, account, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, forked, READ, NOTIFY = shown_changed)]
        #[qproperty(bool, for_parent, READ, NOTIFY = shown_changed)]
        #[qproperty(QString, parent_name, READ, NOTIFY = shown_changed)]
        type RepositorySettings = super::RepositorySettingsRust;

        /// Something of it is another than before.
        #[qsignal]
        fn shown_changed(self: Pin<&mut RepositorySettings>);

        /// The new remote of this name is there.
        #[qsignal]
        fn remote_added(self: Pin<&mut RepositorySettings>, name: &QString);

        /// What was typed like this stands in .gitignore.
        #[qsignal]
        fn ignored_added(self: Pin<&mut RepositorySettings>, typed: &QString);

        /// Adds a remote, or gives the one of this name another address. What is wrong is in `remoteProblem`; if it fails, that is told over the window.
        #[qinvokable]
        fn set_remote(self: Pin<&mut RepositorySettings>, name: &QString, address: &QString, is_new: bool);

        /// Takes a remote out, after a question.
        #[qinvokable]
        fn remove_remote(self: &RepositorySettings, name: &QString);

        /// Name and email for commits here. Both empty: those of all repositories again.
        #[qinvokable]
        fn save_identity(self: Pin<&mut RepositorySettings>, name: &QString, email: &QString);

        /// Adds a file, a folder ("build/") or all with an ending ("*.log") to .gitignore. What is wrong is in `ignoreProblem`.
        #[qinvokable]
        fn ignore(self: Pin<&mut RepositorySettings>, pattern: &QString);

        /// Opens .gitignore in the editor.
        #[qinvokable]
        fn open_ignored(self: &RepositorySettings);

        /// One of `Accounts.keys`. Empty: the address decides.
        #[qinvokable]
        fn use_account(self: Pin<&mut RepositorySettings>, key: &QString);

        /// What the fork is for: the project it comes from, or work of one's own.
        #[qinvokable]
        fn use_fork(self: Pin<&mut RepositorySettings>, for_parent: bool);
    }

    impl cxx_qt::Threading for RepositorySettings {}
    impl cxx_qt::Initialize for RepositorySettings {}
}

/// Behind [`qobject::RepositorySettings`].
#[derive(Default)]
pub struct RepositorySettingsRust {
    asking: Asking,
    /// The one that was open when the window opened.
    repo: Option<Repo>,
    folder: QString,
    remotes: QStringList,
    addresses: QStringList,
    remote_problem: QString,
    /// Name or email are set here.
    own_identity: bool,
    name: QString,
    email: QString,
    identity_problem: QString,
    ignore_problem: QString,
    account: QString,
    forked: bool,
    for_parent: bool,
    /// What it is a fork of, if its service told. Empty otherwise.
    parent_name: QString,
}

/// What a typed line of .gitignore stands for, as far as it can be added here.
fn ignored(typed: &str) -> Result<Ignored, &'static str> {
    const OTHER: &str = "Such a pattern can only be written in the file itself: open it in the editor.";
    let typed = typed.trim();
    if typed.is_empty() {
        return Err("Type a file, a folder with a slash at its end, or an ending such as *.log.");
    }
    let is_plain = |text: &str| !text.contains(['*', '?', '[', ']', '\\', '!', '#']);
    if let Some(ending) = typed.strip_prefix("*.") {
        let is_good = !ending.is_empty() && is_plain(ending) && !ending.contains('/');
        return if is_good { Ok(Ignored::Ending(ending.to_owned())) } else { Err(OTHER) };
    }
    if !is_plain(typed) {
        return Err(OTHER);
    }
    let path = typed.trim_start_matches('/');
    let of = |path: &str| RepoPath::new(path).map_err(|_| "This is no path in the repository.");
    match path.strip_suffix('/') {
        Some(folder) => of(folder).map(Ignored::Folder),
        None => of(path).map(Ignored::File),
    }
}

/// What is wrong with a name and an address for commits. Both empty is right: then those of all repositories count.
fn wrong(name: &str, email: &str) -> &'static str {
    let (name, email) = (name.trim(), email.trim());
    if name.is_empty() != email.is_empty() {
        "Type both, the name and the email address."
    } else if name.contains(['<', '>']) || email.contains(['<', '>']) {
        "A name or an address can't have < or > in it."
    } else if !email.is_empty() && (!email.contains('@') || email.contains(char::is_whitespace)) {
        "This is not an email address."
    } else {
        ""
    }
}

/// Whether the page about forks makes sense. While the service has not answered, a remote with the usual name speaks for it.
const fn is_fork(from: &ForkedFrom, has_use: bool, has_upstream: bool) -> bool {
    match from {
        ForkedFrom::Repository(_) => true,
        ForkedFrom::Nothing => has_use,
        ForkedFrom::NotKnown => has_use || has_upstream,
    }
}

impl qobject::RepositorySettings {
    fn change(mut self: Pin<&mut Self>, change: impl FnOnce(&mut RepositorySettingsRust)) {
        change(&mut self.as_mut().rust_mut());
        self.shown_changed();
    }

    fn read(mut self: Pin<&mut Self>) {
        let Some(repo) = self.repo.clone() else { return };
        let remotes = repo.remotes();
        self.as_mut().change(|object| {
            object.folder = QString::from(&repo.folder().display().to_string());
            let names: Vec<_> = remotes.iter().map(|remote| remote.name.to_string()).collect();
            let address = |remote: &Remote| remote.fetch.as_ref().map(ToString::to_string).unwrap_or_default();
            let addresses: Vec<_> = remotes.iter().map(address).collect();
            object.remotes = texts(names.iter().map(String::as_str));
            object.addresses = texts(addresses.iter().map(String::as_str));
            object.account = repo.account().map(|account| QString::from(&signing::account_key(&account))).unwrap_or_default();
            let fork_use = repo.fork_use();
            let from = repo.forked_from();
            object.forked = is_fork(&from, fork_use.is_some(), names.iter().any(|name| name == "upstream"));
            object.parent_name = match &from {
                ForkedFrom::Repository(parent) => QString::from(&shown::line(parent)),
                ForkedFrom::NotKnown | ForkedFrom::Nothing => QString::default(),
            };
            object.for_parent = fork_use != Some(ForkUse::Own);
        });
        let thread = self.qt_thread();
        self.rust_mut().asking.ask(thread, async move { repo.identity().await }, |object, answer| {
            object.change(|object| match answer {
                Ok(identity) => {
                    let is_here = |scope: Scope| matches!(scope, Scope::Local | Scope::Worktree);
                    let all = [&identity.name, &identity.email];
                    object.own_identity = all.iter().any(|setting| setting.as_ref().is_some_and(|setting| is_here(setting.scope)));
                    let [name, email] = all.map(|setting| QString::from(setting.as_ref().map_or("", |setting| setting.value.as_str())));
                    (object.name, object.email) = (name, email);
                }
                Err(failure) => object.identity_problem = QString::from(&signing::sentence(&failure)),
            });
        });
    }

    fn set_remote(self: Pin<&mut Self>, name: &QString, address: &QString, is_new: bool) {
        let Some(repo) = self.repo.clone() else { return };
        let typed = name.to_string();
        let is_taken = repo.remotes().iter().any(|remote| remote.name.to_string() == typed.trim());
        let name = RemoteName::new(typed.trim()).map_err(|_| "Git takes no remote with this name.".to_owned());
        let name =
            name.and_then(|name| if is_new && is_taken { Err("There is a remote of this name already.".to_owned()) } else { Ok(name) });
        let wanted = name.and_then(|name| adding::address(&address.to_string()).map(|address| (name, address)));
        let problem = match wanted {
            Ok((name, address)) => {
                let (thread, added) = (self.qt_thread(), name.to_string());
                let command = if is_new { Command::AddRemote(name, address) } else { Command::ChangeRemote(name, address) };
                doing::run_then(repo, command, move |is_done| {
                    if is_done && is_new {
                        // The window may be closed by then.
                        let _ = thread.queue(move |object| object.remote_added(&QString::from(&added)));
                    }
                });
                String::new()
            }
            Err(problem) => problem,
        };
        self.change(|object| object.remote_problem = QString::from(&problem));
    }

    fn remove_remote(&self, name: &QString) {
        let (Some(repo), Ok(name)) = (self.repo.clone(), RemoteName::new(name.to_string())) else { return };
        let spot = open::Spot::of(&repo);
        let text = "Its branches are not listed here any more. What is at the remote stays there, and so do your own branches.";
        questions::ask(
            Question::new(format!("Remove the remote {name}?"), text)
                .deleting("Remove", move || doing::run_in(repo.clone(), Command::RemoveRemote(name.clone())))
                .of(spot),
        );
    }

    fn save_identity(self: Pin<&mut Self>, name: &QString, email: &QString) {
        let Some(repo) = self.repo.clone() else { return };
        let (name, email) = (name.to_string().trim().to_owned(), email.to_string().trim().to_owned());
        let problem = wrong(&name, &email);
        if problem.is_empty() {
            let value = |text: String| Some(text).filter(|text| !text.is_empty());
            let set = |key: &str, text: String| ConfigKey::new(key).ok().map(|key| Command::Set(key, value(text)));
            let commands = [set("user.name", name), set("user.email", email)].into_iter().flatten().collect();
            let thread = self.qt_thread();
            doing::run_all(repo, commands, move |_| {
                // The window may be closed by then.
                let _ = thread.queue(qobject::RepositorySettings::read);
            });
        }
        self.change(|object| object.identity_problem = QString::from(problem));
    }

    fn ignore(self: Pin<&mut Self>, pattern: &QString) {
        let Some(repo) = self.repo.clone() else { return };
        let problem = match ignored(&pattern.to_string()) {
            Ok(wanted) => {
                let (thread, typed) = (self.qt_thread(), pattern.clone());
                doing::run_then(repo, Command::Ignore(vec![wanted]), move |is_done| {
                    if is_done {
                        let _ = thread.queue(move |object| object.ignored_added(&typed));
                    }
                });
                ""
            }
            Err(problem) => problem,
        };
        self.change(|object| object.ignore_problem = QString::from(problem));
    }

    fn open_ignored(&self) {
        let (Some(core), Some(repo)) = (open::core(), self.repo.clone()) else { return };
        let Some(file) = RepoPath::new(".gitignore").ok().and_then(|path| repo.path_of(&path)) else { return };
        desk::spawn(async move {
            if !file.exists() {
                notices::trouble("There is no .gitignore yet.", "It is made with the first thing that you add to it.");
            } else if let Err(failure) = core.open_in_editor(&file, None).await {
                notices::trouble("The editor could not be opened.", &signing::sentence(&failure));
            }
        });
    }

    fn use_account(self: Pin<&mut Self>, key: &QString) {
        let Some(repo) = self.repo.clone() else { return };
        let state = desk::state();
        let account = signing::account(&key.to_string(), state.accounts().iter().map(|saved| &saved.account.id));
        repo.use_account(account);
        self.read();
    }

    fn use_fork(self: Pin<&mut Self>, for_parent: bool) {
        let Some(repo) = self.repo.clone() else { return };
        repo.set_fork_use(if for_parent { ForkUse::Parent } else { ForkUse::Own });
        self.read();
    }
}

impl cxx_qt::Initialize for qobject::RepositorySettings {
    fn initialize(mut self: Pin<&mut Self>) {
        self.as_mut().rust_mut().repo = open::repo();
        open::events().listen(self.qt_thread(), |object, event| match event {
            // What is changed in files is nothing of this.
            Event::Changed(id, Part::Settings | Part::Refs | Part::Service) if object.repo.as_ref().is_some_and(|repo| repo.id() == id) => {
                object.read();
            }
            Event::Accounts => object.read(),
            _ => {}
        });
        self.read();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_typed_becomes_a_line_of_the_file() {
        let path = |text: &str| RepoPath::new(text).unwrap();
        assert_eq!(ignored(" *.log "), Ok(Ignored::Ending("log".into())));
        assert_eq!(ignored("/build/"), Ok(Ignored::Folder(path("build"))));
        assert_eq!(ignored("notes/me.txt"), Ok(Ignored::File(path("notes/me.txt"))));
        for other in ["", "a*b", "!kept", "*.", "*.a/b", "../out", "/"] {
            assert!(ignored(other).is_err(), "{other:?}");
        }
    }

    #[test]
    fn what_the_service_says_of_a_fork_counts_more_than_a_remote() {
        let parent = ForkedFrom::Repository("boats/bow".into());
        assert!(is_fork(&parent, false, false));
        assert!(is_fork(&ForkedFrom::NotKnown, false, true) && !is_fork(&ForkedFrom::NotKnown, false, false));
        assert!(!is_fork(&ForkedFrom::Nothing, false, true), "it was asked and names none");
        assert!(is_fork(&ForkedFrom::Nothing, true, false), "what was chosen can be changed");
    }

    #[test]
    fn a_name_comes_with_its_address_or_not_at_all() {
        assert_eq!([wrong("", " "), wrong("Mara Lind", "mara@example.org")], ["", ""]);
        for (name, email) in [("Mara", ""), ("", "mara@example.org"), ("Mara <x>", "mara@example.org"), ("Mara", "mara")] {
            assert!(wrong(name, email).ends_with('.'), "{name:?} {email:?}");
        }
    }
}
