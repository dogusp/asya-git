//! Who gets the token: only the account's own server, over https, at its port and inside its folder (docs/ARCHITECTURE.md §7).
//!
//! The rule holds twice. [`settings`] make `git` itself come to us for that server only, and [`owned`] looks at every question again.
//!
//! How `git` orders helpers was read in `credential.c` of 2.39 and 2.98 and tried with 2.98. It collects `credential.helper` and every
//! `credential.<address>.helper` that fits, in the order of its configuration, and an empty value forgets all collected so far. What stands in
//! the environment (`GIT_CONFIG_COUNT`) comes last. So an empty value for the account's address takes the user's helpers out for this
//! address and nowhere else, and ours stands alone there. That matters: after a sign-in that worked `git` gives name and password to *all*
//! helpers to keep, and `git-credential-store` would write our token into a file.
//!
//! Two things about names, tried too. `git` takes `git.example.` for `git.example`, as DNS does, and so do we. And it writes the underscore
//! of `my_host` as `%5F` before it compares, which then fits no address at all; but an address it can't read as one it takes apart and
//! compares piece by piece, and `https://my%5Fhost%3A8443` is such a one. The name then has to be written the same way, in small letters,
//! and a path would have to be the whole path, so a folder can't be named that way.

use std::{ffi::OsString, path::Path};

use asya_for_git_model::{AccountId, Host, RemoteAddress};

use crate::wire::Asked;

/// The server's name can't be written into the settings of `git` so that it means this server and no other.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "Git can't be told to ask for a sign-in at a server with this name, so pull and push don't work there with your account. The server needs a name without special characters"
)]
pub struct NoSetting;

/// Whether `git` and we read this name, with its port, in the same way. A `*` would even stand for every name.
fn is_plain(server: &str) -> bool {
    !server.is_empty() && server.bytes().all(|byte| byte.is_ascii_alphanumeric() || b".-_:[]".contains(&byte))
}

/// The address of the remote `git` asks for, if the account's sign-in may be given to it.
pub(crate) fn owned(account: &AccountId, asked: &Asked) -> Option<RemoteAddress> {
    if asked.protocol != "https" || !is_plain(&asked.host) {
        return None;
    }
    let path = match asked.path.as_deref().filter(|path| !path.is_empty()) {
        Some(path) => encoded(path),
        // For the whole of a host the path changes nothing. For a folder of one it decides, so without it the answer is no.
        None if account.host.as_str().contains('/') => return None,
        None => "repository".to_owned(),
    };
    [asked.host.clone(), without_last_dot(&asked.host)]
        .iter()
        .filter_map(|host| RemoteAddress::parse(&format!("https://{host}/{path}")).ok())
        .find(|remote| account.host.owns(remote))
}

/// `git.example:8443` for `git.example.:8443`: the same server.
fn without_last_dot(host: &str) -> String {
    let (name, port) = host.find(':').map_or((host, ""), |at| host.split_at(at));
    format!("{}{port}", name.strip_suffix('.').unwrap_or(name))
}

/// The path as it stands in an address: `git` hands it over decoded.
fn encoded(path: &str) -> String {
    let mut out = String::with_capacity(path.len());
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"/-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// The settings that lead `git` to `helper` for this server, and for it alone.
pub(crate) fn settings(host: &Host, helper: &Path) -> Result<Vec<(String, OsString)>, NoSetting> {
    let (server, folder) = host.as_str().split_once('/').map_or((host.as_str(), None), |(server, folder)| (server, Some(folder)));
    if !is_plain(server) {
        return Err(NoSetting);
    }
    let address = match (server.contains('_'), folder) {
        (false, _) => host.url(),
        (true, None) => format!("https://{}", server.replace('_', "%5F").replace(':', "%3A")),
        (true, Some(_)) => return Err(NoSetting),
    };
    let helpers = format!("credential.{address}.helper");
    Ok(vec![
        (helpers.clone(), OsString::new()),
        (helpers, as_command(helper)),
        // Then `git` says the path too, which decides if the server lies in a folder of its host.
        (format!("credential.{address}.useHttpPath"), "true".into()),
    ])
}

/// A path as a credential helper. `git` hands such a value to a shell, so it stands in quotes.
fn as_command(program: &Path) -> OsString {
    let mut out = OsString::from("!'");
    out.push(quoted(program));
    out.push("'");
    out
}

#[cfg(unix)]
fn quoted(program: &Path) -> OsString {
    use std::os::unix::ffi::{OsStrExt as _, OsStringExt as _};
    let mut out = Vec::new();
    for &byte in program.as_os_str().as_bytes() {
        if byte == b'\'' {
            out.extend_from_slice(br"'\''");
        } else {
            out.push(byte);
        }
    }
    OsString::from_vec(out)
}

/// The shell of Git for Windows takes slashes, and no backslash is lost then.
#[cfg(not(unix))]
fn quoted(program: &Path) -> OsString {
    program.to_string_lossy().replace('\\', "/").replace('\'', r"'\''").into()
}

#[cfg(test)]
pub(crate) mod tests {
    use asya_for_git_model::ServiceKind;
    use proptest::prelude::*;

    use super::*;

    pub(crate) fn account(host: &str) -> AccountId {
        AccountId { service: ServiceKind::GitLab, host: Host::parse(host).unwrap(), user: "7".into() }
    }

    fn asked(protocol: &str, host: &str, path: Option<&str>) -> Asked {
        Asked { protocol: protocol.into(), host: host.into(), path: path.map(str::to_owned), user: None }
    }

    #[test]
    fn only_the_accounts_own_server() {
        let account = account("git.example");
        for (host, path) in
            [("git.example", None), ("GIT.example", None), ("git.example:443", Some("a/b.git")), ("git.example", Some("a b/ü"))]
        {
            assert!(owned(&account, &asked("https", host, path)).is_some(), "{host} {path:?}");
        }
        for (protocol, host) in [
            ("http", "git.example"),
            ("ssh", "git.example"),
            ("", "git.example"),
            ("HTTPS", "git.example"),
            ("https", ""),
            ("https", "git.example:8443"),
            ("https", "git.example.evil.example"),
            ("https", "evil-git.example"),
            ("https", "other.example"),
            ("https", "git.example@evil.example"),
            ("https", "evil.example/git.example"),
            ("https", "evil.example#git.example"),
            ("https", "git.example\n"),
            ("https", "git.example\r"),
            ("https", "git%2eexample"),
            ("https", "git.example\\"),
            ("https", "gıt.example"),
            ("https", "git.example.."),
            ("https", ".git.example"),
            ("https", "git_example"),
        ] {
            assert_eq!(owned(&account, &asked(protocol, host, None)), None, "{protocol} {host:?}");
        }
    }

    #[test]
    fn a_server_in_a_folder_owns_that_folder() {
        let account = account("https://git.example:8443/lab");
        for path in ["lab/a/b.git", "lab/x/../a.git", "lab/%2e%2e/a.git"] {
            assert!(owned(&account, &asked("https", "git.example:8443", Some(path))).is_some(), "{path}");
        }
        for path in [None, Some(""), Some("lab"), Some("other/a.git"), Some("laboratory/a.git"), Some("lab/../other/a.git"), Some("../a")] {
            assert_eq!(owned(&account, &asked("https", "git.example:8443", path)), None, "{path:?}");
        }
        assert_eq!(owned(&account, &asked("https", "git.example", Some("lab/a.git"))), None);
    }

    #[test]
    fn the_path_arrives_whole() {
        let remote = owned(&account("git.example"), &asked("https", "git.example", Some("a b/c?d#e%f.git"))).unwrap();
        assert_eq!(remote.repository(), ["a b", "c?d#e%f"]);
    }

    #[test]
    fn a_dot_at_the_end_changes_nothing() {
        for (server, host) in [("git.example", "git.example."), ("git.example:8443", "git.example.:8443"), ("git.example.", "git.example.")]
        {
            assert!(owned(&account(server), &asked("https", host, Some("a/b.git"))).is_some(), "{server} {host}");
        }
        assert_eq!(owned(&account("git.example"), &asked("https", "git.example.:8443", None)), None);
        let remote = owned(&account("git.example"), &asked("https", "git.example.", Some("a/b.git"))).unwrap();
        assert_eq!(remote.to_git(), "https://git.example/a/b.git");
    }

    #[test]
    fn an_underscore_is_named_as_git_can_find_it() {
        assert!(owned(&account("my_host:8443"), &asked("https", "my_host:8443", Some("a/b.git"))).is_some());
        let first = |host: &str| settings(&Host::parse(host).unwrap(), Path::new("/helper")).map(|settings| settings[0].0.clone());
        assert_eq!(first("my_host").as_deref(), Ok("credential.https://my%5Fhost.helper"));
        assert_eq!(first("my_host:8443").as_deref(), Ok("credential.https://my%5Fhost%3A8443.helper"));
        assert_eq!(first("my_host/lab"), Err(NoSetting));
        assert_eq!(first("git.example/my_lab").as_deref(), Ok("credential.https://git.example/my_lab.helper"));
    }

    /// `*` is every name to `git`.
    #[test]
    fn a_name_that_means_more_than_itself_gets_no_setting() {
        for name in ["*.example", "git.example,other", "a(b)"] {
            if let Ok(host) = Host::parse(name) {
                assert_eq!(settings(&host, Path::new("/helper")), Err(NoSetting), "{name}");
            }
        }
    }

    #[test]
    fn settings_name_the_server() {
        let settings = settings(&Host::parse("git.example:8443/lab").unwrap(), Path::new("/opt/it's/helper")).unwrap();
        assert_eq!(
            settings,
            [
                ("credential.https://git.example:8443/lab.helper".to_owned(), OsString::new()),
                ("credential.https://git.example:8443/lab.helper".to_owned(), r"!'/opt/it'\''s/helper'".into()),
                ("credential.https://git.example:8443/lab.useHttpPath".to_owned(), "true".into()),
            ]
        );
    }

    proptest! {
        #[test]
        fn no_other_host_ever(host in "[a-z.@/:#?%\\\\ \\n\\r\\[\\]-]{0,12}(git\\.example)?[a-z.@/:#?%\\\\ \\n\\r-]{0,12}", path in proptest::option::of(".{0,20}")) {
            let is_ours = ["git.example", "git.example:", "git.example.", "git.example.:"].contains(&host.as_str());
            if owned(&account("git.example"), &asked("https", &host, path.as_deref())).is_some() {
                prop_assert!(is_ours, "{:?}", host);
            }
        }
    }
}
