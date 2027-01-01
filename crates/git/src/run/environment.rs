//! What stands in the environment of git: the user's own, with what would change the form of the answers or lead to another repository taken
//! out, and our helper if git may ask.

use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

use secrecy::{ExposeSecret as _, SecretString};

use super::Install;

/// Lets one run of git, or of what it starts to sign, ask the app for a sign-in, a passphrase or whether an SSH host is the right one.
#[derive(Debug, Clone)]
pub struct Asking {
    /// The program `asya-for-git-helper`, with its whole path. It is the askpass program of the run.
    pub helper: PathBuf,
    /// Where the app listens.
    pub address: OsString,
    /// What the helper shows the app, for this one run.
    pub key: SecretString,
    /// Settings that make the helper the only credential helper for the server of the account; empty without an account. After a sign-in that worked
    /// git tells every helper of its list to store it, and one of the user's could write our token into a file.
    pub settings: Vec<(String, OsString)>,
}

/// A repository that is named to git instead of being looked for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Named {
    pub(crate) git_dir: PathBuf,
    /// The folder with its files. None for a bare one.
    pub(crate) root: Option<PathBuf>,
}

/// What a run does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Access {
    /// It changes something, so it may start hooks and may fetch what a partial clone left out.
    pub(crate) writes: bool,
    /// It reaches another computer.
    pub(crate) reaches: bool,
    /// Folders of this computer count as other computers: the user chose one as a remote.
    pub(crate) folders: bool,
}

/// The names of our own variables start so. They are only for one run.
const OURS: &str = "ASYA_FOR_GIT_";
/// Where the helper finds the app.
const ADDRESS: &str = "ASYA_FOR_GIT_ADDRESS";
/// What it says there.
const KEY: &str = "ASYA_FOR_GIT_KEY";
/// The askpass program the user has: the helper starts it for a server that is not the account's.
const OWN_ASKPASS: &str = "ASYA_FOR_GIT_OWN_ASKPASS";
/// No protocol has this name. A list with only this in it allows none.
const NO_PROTOCOL: &str = "none";

/// Variables of the user's own shell that would show git another repository, or make it write what is not expected.
const TAKEN_OUT: &[&str] = &[
    "GIT_ALTERNATE_OBJECT_DIRECTORIES",
    "GIT_ATTR_SOURCE",
    "GIT_COMMON_DIR",
    "GIT_CONFIG",
    "GIT_CONFIG_PARAMETERS",
    "GIT_DIFF_OPTS",
    "GIT_DIR",
    "GIT_EXTERNAL_DIFF",
    "GIT_GLOB_PATHSPECS",
    "GIT_ICASE_PATHSPECS",
    "GIT_IMPLICIT_WORK_TREE",
    "GIT_INDEX_FILE",
    "GIT_NAMESPACE",
    "GIT_NOGLOB_PATHSPECS",
    "GIT_OBJECT_DIRECTORY",
    "GIT_PREFIX",
    "GIT_QUARANTINE_PATH",
    "GIT_REFLOG_ACTION",
    "GIT_REPLACE_REF_BASE",
    "GIT_SHALLOW_FILE",
    "GIT_WORK_TREE",
    // The helper reads it as what kind of question `ssh` has.
    "SSH_ASKPASS_PROMPT",
    // These write into the error output, which is read to explain a failure.
    "GIT_CURL_VERBOSE",
    "GIT_TRACE",
    "GIT_TRACE2",
    "GIT_TRACE2_EVENT",
    "GIT_TRACE2_PERF",
    "GIT_TRACE_CURL",
    "GIT_TRACE_PACKET",
    "GIT_TRACE_PACK_ACCESS",
    "GIT_TRACE_PERFORMANCE",
    "GIT_TRACE_REFS",
    "GIT_TRACE_SETUP",
    "GIT_TRACE_SHALLOW",
];

/// The variables every run has. None takes one out. `letters` is what the user has as `LC_ALL`.
pub(crate) fn fixed(
    install: &Install,
    named: Option<&Named>,
    access: Access,
    letters: Option<OsString>,
) -> Vec<(OsString, Option<OsString>)> {
    // The later one of two counts, so ours come after those of the user.
    let of_the_user = install.of_the_user.iter().filter(|(name, _)| !name.starts_with(OURS));
    let mut variables: Vec<(OsString, Option<OsString>)> = of_the_user.map(|(name, value)| (name.into(), value.clone())).collect();
    variables.extend(TAKEN_OUT.iter().map(|name| (name.into(), None)));
    variables.extend(language(letters));
    let mut set = |name: &str, value: &OsStr| variables.push((name.into(), Some(value.into())));
    // Nobody sits at a terminal.
    set("GIT_TERMINAL_PROMPT", "0".as_ref());
    if !access.writes {
        // Looking at a partial clone fetches nothing. 2.39.4 and 2.45 know this variable; for those before them no protocol is allowed, which ends
        // the same fetch.
        set("GIT_NO_LAZY_FETCH", "1".as_ref());
    }
    if access.writes {
        // Nobody could type into an editor. A message that Git proposes is taken as it is; `:` is what Git knows as no editor.
        for name in ["GIT_EDITOR", "GIT_SEQUENCE_EDITOR"] {
            set(name, ":".as_ref());
        }
    }
    if access.reaches {
        // `ext::` and every other helper could start a program. This stands above all configuration, and it holds for submodules too. Folders of
        // this computer are in it only if the user chose one: a repository could name one as its submodule (CVE-2022-39253).
        set("GIT_ALLOW_PROTOCOL", if access.folders { "file:http:https:ssh" } else { "http:https:ssh" }.as_ref());
    } else if !access.writes {
        set("GIT_ALLOW_PROTOCOL", NO_PROTOCOL.as_ref());
    }
    for (name, value) in [
        ("GIT_EXEC_PATH", &install.parts),
        ("GIT_TEMPLATE_DIR", &install.templates),
        ("GIT_SSL_CAINFO", &install.certificates),
        ("GIT_CONFIG_SYSTEM", &install.system_config),
        ("GIT_CONFIG_GLOBAL", &install.global_config),
    ] {
        if let Some(value) = value {
            set(name, value.as_os_str());
        }
    }
    if let Some(named) = named {
        set("GIT_DIR", named.git_dir.as_os_str());
        if let Some(root) = &named.root {
            set("GIT_WORK_TREE", root.as_os_str());
        }
    }
    variables
}

/// The words git explains a failure with are read, so they are the English ones. Hooks see this too, so the letters stay those of the user: `LC_ALL=C`
/// would take the umlauts from every program they start. `LC_ALL` stands above the others, so its value moves to where it matters.
fn language(all: Option<OsString>) -> Vec<(OsString, Option<OsString>)> {
    let mut variables = vec![("LC_ALL".into(), None), ("LC_MESSAGES".into(), Some("C".into()))];
    if let Some(all) = all.filter(|all| !all.is_empty()) {
        variables.push(("LC_CTYPE".into(), Some(all)));
    }
    variables
}

/// The variables of a run that may ask. `count` is how many settings stand in the environment already; ours belong after them.
pub(crate) fn asking(asking: &Asking, own_askpass: Option<OsString>, count: usize) -> Vec<(OsString, Option<OsString>)> {
    let mut variables: Vec<(OsString, Option<OsString>)> = vec![(OWN_ASKPASS.into(), own_askpass)];
    let mut set = |name: String, value: OsString| variables.push((name.into(), Some(value)));
    set("GIT_ASKPASS".into(), asking.helper.clone().into());
    set("SSH_ASKPASS".into(), asking.helper.clone().into());
    // OpenSSH 8.4 and newer: also without a terminal or a screen of X11.
    set("SSH_ASKPASS_REQUIRE".into(), "force".into());
    set(ADDRESS.into(), asking.address.clone());
    set(KEY.into(), asking.key.expose_secret().into());
    if asking.settings.is_empty() {
        return variables;
    }
    for (number, (key, value)) in (count..).zip(&asking.settings) {
        set(format!("GIT_CONFIG_KEY_{number}"), key.into());
        set(format!("GIT_CONFIG_VALUE_{number}"), value.clone());
    }
    set("GIT_CONFIG_COUNT".into(), (count + asking.settings.len()).to_string().into());
    variables
}

/// The askpass program git would start for this user, in the order git has. One that is set to nothing means none.
pub(crate) fn own_askpass(variable: impl Fn(&str) -> Option<OsString>, configured: Option<OsString>) -> Option<OsString> {
    variable("GIT_ASKPASS").or(configured).or_else(|| variable("SSH_ASKPASS")).filter(|program| !program.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    const READ: Access = Access { writes: false, reaches: false, folders: false };

    fn find<'a>(variables: &'a [(OsString, Option<OsString>)], name: &str) -> Option<&'a str> {
        variables.iter().rfind(|(key, _)| key == name)?.1.as_deref()?.to_str()
    }

    fn ours(settings: &[(&str, &str)]) -> Asking {
        let settings = settings.iter().map(|(key, value)| ((*key).to_owned(), value.into())).collect();
        Asking { helper: "/opt/helper".into(), address: "/run/asya".into(), key: "one-time".into(), settings }
    }

    #[test]
    fn nothing_of_the_shell_leads_elsewhere() {
        let variables = fixed(&Install::default(), None, READ, None);
        for name in ["GIT_DIR", "GIT_WORK_TREE", "LC_ALL", "SSH_ASKPASS_PROMPT"] {
            assert!(variables.iter().any(|(found, value)| found == name && value.is_none()), "{name}");
        }
        assert_eq!(find(&variables, "GIT_TERMINAL_PROMPT"), Some("0"));
        assert_eq!(find(&variables, "GIT_CONFIG_GLOBAL"), None);
    }

    #[test]
    fn only_what_asks_reaches_other_computers() {
        let protocols = |writes, asks| {
            let variables = fixed(&Install::default(), None, Access { writes, reaches: asks, folders: false }, None);
            (find(&variables, "GIT_ALLOW_PROTOCOL").map(str::to_owned), find(&variables, "GIT_NO_LAZY_FETCH").is_some())
        };
        assert_eq!(protocols(false, false), (Some("none".into()), true));
        assert_eq!(protocols(true, true), (Some("http:https:ssh".into()), false));
        // A hook has the user's own.
        assert_eq!(protocols(true, false), (None, false));
        let chosen = fixed(&Install::default(), None, Access { writes: true, reaches: true, folders: true }, None);
        assert_eq!(find(&chosen, "GIT_ALLOW_PROTOCOL"), Some("file:http:https:ssh"));
        // Nobody would see an editor.
        assert_eq!((find(&chosen, "GIT_EDITOR"), find(&chosen, "GIT_SEQUENCE_EDITOR")), (Some(":"), Some(":")));
    }

    #[test]
    fn a_repository_can_be_named() {
        let named = Named { git_dir: "/srv/a.git".into(), root: None };
        let variables = fixed(&Install::default(), Some(&named), READ, None);
        assert_eq!((find(&variables, "GIT_DIR"), find(&variables, "GIT_WORK_TREE")), (Some("/srv/a.git"), None));
        let named = Named { root: Some("/home/mara".into()), ..named };
        assert_eq!(find(&fixed(&Install::default(), Some(&named), READ, None), "GIT_WORK_TREE"), Some("/home/mara"));
    }

    #[test]
    fn the_letters_stay_those_of_the_user() {
        let variables = language(Some("tr_TR.UTF-8".into()));
        assert_eq!((find(&variables, "LC_MESSAGES"), find(&variables, "LC_CTYPE")), (Some("C"), Some("tr_TR.UTF-8")));
        assert!(language(None).iter().all(|(name, _)| name != "LC_CTYPE"));
    }

    #[test]
    fn our_settings_come_after_those_that_stand_there() {
        let server = "credential.https://git.example.helper";
        let variables = asking(&ours(&[(server, ""), (server, "!'/opt/helper'")]), None, 1);
        assert_eq!(find(&variables, "GIT_CONFIG_COUNT"), Some("3"));
        assert_eq!((find(&variables, "GIT_CONFIG_KEY_1"), find(&variables, "GIT_CONFIG_VALUE_1")), (Some(server), Some("")));
        assert_eq!((find(&variables, "GIT_CONFIG_KEY_2"), find(&variables, "GIT_CONFIG_VALUE_2")), (Some(server), Some("!'/opt/helper'")));
        assert_eq!((find(&variables, "SSH_ASKPASS"), find(&variables, "SSH_ASKPASS_REQUIRE")), (Some("/opt/helper"), Some("force")));
        assert_eq!((find(&variables, ADDRESS), find(&variables, KEY)), (Some("/run/asya"), Some("one-time")));
    }

    #[test]
    fn without_an_account_no_setting_is_touched() {
        let variables = asking(&ours(&[]), Some("/usr/bin/ask".into()), 2);
        assert!(variables.iter().all(|(name, _)| !name.to_string_lossy().starts_with("GIT_CONFIG")));
        assert_eq!(find(&variables, OWN_ASKPASS), Some("/usr/bin/ask"));
    }

    #[test]
    fn hooks_see_what_the_user_has_and_never_what_is_ours() {
        let own = |name: &str, value: Option<&str>| (name.to_owned(), value.map(OsString::from));
        let install = Install {
            of_the_user: vec![
                own("QT_PLUGIN_PATH", Some("/opt/qt")),
                own("QML_IMPORT_PATH", None),
                own("GIT_DIR", Some("/elsewhere")),
                own("GIT_TERMINAL_PROMPT", Some("1")),
                own(KEY, Some("old")),
            ],
            ..Install::default()
        };
        let variables = fixed(&install, None, Access { writes: true, ..READ }, None);
        assert_eq!(find(&variables, "QT_PLUGIN_PATH"), Some("/opt/qt"));
        assert!(variables.contains(&("QML_IMPORT_PATH".into(), None)));
        assert_eq!((find(&variables, "GIT_DIR"), find(&variables, "GIT_TERMINAL_PROMPT")), (None, Some("0")));
        assert!(!variables.iter().any(|(name, _)| name == KEY));
    }

    #[test]
    fn the_users_askpass_is_looked_for_as_git_does() {
        let look = |git: Option<&str>, configured: Option<&str>, ssh: Option<&str>| {
            own_askpass(|name| if name == "GIT_ASKPASS" { git } else { ssh }.map(OsString::from), configured.map(OsString::from))
        };
        assert_eq!(look(Some("a"), Some("b"), Some("c")), Some("a".into()));
        assert_eq!(look(None, Some("b"), Some("c")), Some("b".into()));
        assert_eq!(look(None, None, Some("c")), Some("c".into()));
        assert_eq!(look(Some(""), Some("b"), None), None);
        assert_eq!(look(None, None, None), None);
    }

    #[test]
    fn the_key_is_not_printed() {
        assert!(!format!("{:?}", ours(&[])).contains("one-time"));
    }
}
