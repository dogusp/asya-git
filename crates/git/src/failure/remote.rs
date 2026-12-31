//! What goes wrong on the way to a remote and there: the words of git, curl, OpenSSH and of the three services.

use asya_for_git_model::{FailureKind, RepoPath};

use super::words::{after, between, last_line_with, quoted};

pub(super) fn kind(text: &str) -> Option<FailureKind> {
    // From the exact to the general: a refused push also says that the remote hung up.
    [service, push, ssh, http, reach].iter().find_map(|find| find(text))
}

/// What the service itself says about a push. Its words are for people and change; what is not known here is still `RefusedByRule` with them.
fn service(text: &str) -> Option<FailureKind> {
    if !text.contains("remote rejected]") && !text.contains("hook declined") {
        return None;
    }
    let small = text.to_lowercase();
    if ["push protection", "push cannot contain secrets", "secrets detected in code changes", "secret detected"]
        .iter()
        .any(|words| small.contains(words))
    {
        return Some(FailureKind::SecretFound(words_of_service(text)));
    }
    let large: Vec<_> = text
        .lines()
        .filter_map(|line| {
            let (before, _) = line.split_once("; this exceeds")?;
            RepoPath::new(after(before, "File ")?.rsplit_once(" is ")?.0).ok()
        })
        .collect();
    if !large.is_empty() {
        return Some(FailureKind::FileTooLarge(large));
    }
    let words = words_of_service(text);
    if !words.is_empty() {
        return Some(FailureKind::RefusedByRule(words));
    }
    let line = last_line_with(text, "remote rejected]")?;
    Some(FailureKind::RefusedByRule(reason(line)?.to_owned()))
}

/// The lines the other side sent, without its progress.
fn words_of_service(text: &str) -> String {
    let lines: Vec<_> = text
        .lines()
        .filter_map(|line| line.strip_prefix("remote:"))
        .map(|line| line.trim().trim_start_matches("error: "))
        .filter(|line| !line.is_empty() && !line.starts_with("Resolving deltas") && !line.starts_with("Processing changes"))
        .collect();
    lines.join("\n")
}

/// `! [rejected] main -> main (fetch first)`: what stands in the last brackets.
fn reason(line: &str) -> Option<&str> {
    Some(line.trim_end().strip_suffix(')')?.rsplit_once('(')?.1)
}

fn push(text: &str) -> Option<FailureKind> {
    let line = last_line_with(text, "[rejected]")?;
    match reason(line)? {
        "stale info" | "remote ref updated since checkout" => Some(FailureKind::LeaseLost),
        "fetch first" | "non-fast-forward" | "needs force" => Some(FailureKind::BehindRemote),
        "already exists" => {
            let name = after(line, "[rejected]")?.split("->").next()?.trim();
            Some(FailureKind::Exists(name.to_owned()))
        }
        _ => None,
    }
}

fn ssh(text: &str) -> Option<FailureKind> {
    if text.contains("REMOTE HOST IDENTIFICATION HAS CHANGED") {
        let host = between(text, "Host key for ", " has changed").unwrap_or_default();
        return Some(FailureKind::HostChanged(host.to_owned()));
    }
    // Somebody took the key back: that is worse than a new one, and nothing to say yes to.
    let revoked = " was revoked and you have requested strict checking";
    if text.contains(revoked) || text.contains("REVOKED HOST KEY DETECTED") {
        let host = between(text, " host key for ", revoked).unwrap_or_default();
        return Some(FailureKind::HostChanged(host.to_owned()));
    }
    if text.contains("Host key verification failed") {
        let host = between(text, "authenticity of host '", "'")
            .map(|host| host.split(" (").next().unwrap_or(host))
            .or_else(|| between(text, " host key is known for ", " and you"))
            .unwrap_or_default();
        return Some(FailureKind::HostUnknown(host.to_owned()));
    }
    if let Some(line) = last_line_with(text, "Permission denied (") {
        let host = line.split_once(": Permission denied (").map_or("", |(who, _)| who.rsplit('@').next().unwrap_or(who));
        return Some(FailureKind::SignIn(host.to_owned()));
    }
    None
}

fn http(text: &str) -> Option<FailureKind> {
    if ["Authentication failed for ", "could not read Username for ", "could not read Password for ", "HTTP Basic: Access denied"]
        .iter()
        .any(|words| text.contains(words))
    {
        return Some(FailureKind::SignIn(host(text)));
    }
    if [
        "server certificate verification failed",
        "SSL certificate problem",
        "SSL: no alternative certificate subject name",
        "SSL peer certificate",
        "schannel: SNI or certificate check failed",
        "SEC_E_UNTRUSTED_ROOT",
    ]
    .iter()
    .any(|words| text.contains(words))
    {
        return Some(FailureKind::Certificate(host(text)));
    }
    let small = text.to_lowercase();
    if ["repository not found", "does not appear to be a git repository", "project you were looking for could not be found"]
        .iter()
        .any(|words| small.contains(words))
        || last_line_with(text, "fatal: repository '").is_some_and(|line| line.contains("' not found"))
    {
        return Some(FailureKind::NotFound);
    }
    if ["Write access to repository not granted", "marked as read only", "You are not allowed to push", "not allowed to upload code"]
        .iter()
        .any(|words| text.contains(words))
        || text.lines().any(|line| line.contains("Permission to ") && line.contains(" denied to "))
    {
        return Some(FailureKind::NoPermission);
    }
    let status = after(text, "The requested URL returned error: ")?;
    let status: u16 = status[..status.find(|c: char| !c.is_ascii_digit()).unwrap_or(status.len())].parse().ok()?;
    match status {
        401 => Some(FailureKind::SignIn(host(text))),
        403 => Some(FailureKind::NoPermission),
        404 | 410 => Some(FailureKind::NotFound),
        429 | 500..=599 => Some(FailureKind::ServiceTrouble(status)),
        _ => None,
    }
}

fn reach(text: &str) -> Option<FailureKind> {
    [
        "Could not resolve host",
        "Could not resolve proxy",
        "Name or service not known",
        "Temporary failure in name resolution",
        "Failed to connect to ",
        "Couldn't connect to server",
        "Connection timed out",
        "Connection refused",
        "Connection reset by ",
        "Connection closed by ",
        "Network is unreachable",
        "No route to host",
        "Operation timed out",
        "Operation too slow",
        "Recv failure",
        "RPC failed; curl",
        "unexpected disconnect while reading sideband packet",
    ]
    .iter()
    .any(|words| text.contains(words))
    .then_some(FailureKind::Offline)
}

/// The host of the address git names with the failure.
fn host(text: &str) -> String {
    let line = ["for 'http", "access 'http"].iter().find_map(|words| last_line_with(text, words));
    let address = line.and_then(quoted).and_then(|address| after(address, "://")).unwrap_or_default();
    address.split(['/', '\'']).next().unwrap_or_default().to_owned()
}

#[cfg(test)]
mod tests {
    use FailureKind as K;

    use super::*;

    #[test]
    fn the_way_there() {
        for (text, wanted) in [
            (
                "remote: Invalid username or token.\nfatal: Authentication failed for 'https://git.example/a/b.git/'",
                K::SignIn("git.example".into()),
            ),
            (
                "fatal: could not read Username for 'https://git.example:8443': terminal prompts disabled",
                K::SignIn("git.example:8443".into()),
            ),
            ("fatal: unable to access 'https://git.example/a/': The requested URL returned error: 403", K::NoPermission),
            ("fatal: unable to access 'https://git.example/a/': The requested URL returned error: 503", K::ServiceTrouble(503)),
            ("fatal: unable to access 'https://git.example/a/': Could not resolve host: git.example", K::Offline),
            (
                "fatal: unable to access 'https://git.example/a/': SSL certificate problem: self-signed certificate",
                K::Certificate("git.example".into()),
            ),
            ("remote: Repository not found.\nfatal: repository 'https://git.example/a/' not found", K::NotFound),
            ("fatal: '/srv/none' does not appear to be a git repository\nfatal: Could not read from remote repository.", K::NotFound),
            (
                "git@git.example: Permission denied (publickey).\nfatal: Could not read from remote repository.",
                K::SignIn("git.example".into()),
            ),
            ("ERROR: Permission to a/b.git denied to mara.\nfatal: Could not read from remote repository.", K::NoPermission),
            (
                "@ WARNING: REMOTE HOST IDENTIFICATION HAS CHANGED! @\nHost key for git.example has changed and you have requested strict checking.\nHost key verification failed.",
                K::HostChanged("git.example".into()),
            ),
            (
                "@       WARNING: REVOKED HOST KEY DETECTED!               @\nThe ED25519 host key for git.example is marked as revoked.\nED25519 host key for git.example was revoked and you have requested strict checking.\nHost key verification failed.",
                K::HostChanged("git.example".into()),
            ),
            (
                "No ED25519 host key is known for git.example and you have requested strict checking.\nHost key verification failed.",
                K::HostUnknown("git.example".into()),
            ),
            (
                "The authenticity of host 'git.example (192.0.2.1)' can't be established.\nHost key verification failed.",
                K::HostUnknown("git.example".into()),
            ),
            ("ssh: connect to host git.example port 22: Connection refused", K::Offline),
        ] {
            assert_eq!(kind(text), Some(wanted), "{text}");
        }
        assert_eq!(kind("fatal: something else"), None);
    }

    #[test]
    fn a_push_that_is_refused() {
        for (text, wanted) in [
            (" ! [rejected]        main -> main (fetch first)\nerror: failed to push some refs", K::BehindRemote),
            (" ! [rejected]        main -> main (non-fast-forward)", K::BehindRemote),
            ("!\trefs/heads/main:refs/heads/main\t[rejected] (stale info)", K::LeaseLost),
            (" ! [rejected]        v1 -> v1 (already exists)", K::Exists("v1".into())),
            (
                "remote: error: GH006: Protected branch update failed for refs/heads/main.\nremote: \n ! [remote rejected] main -> main (protected branch hook declined)",
                K::RefusedByRule("GH006: Protected branch update failed for refs/heads/main.".into()),
            ),
            (
                " ! [remote rejected] main -> main (branch is currently checked out)",
                K::RefusedByRule("branch is currently checked out".into()),
            ),
            (
                "remote: error: File big/a b.bin is 120.00 MB; this exceeds GitHub's file size limit of 100.00 MB\nremote: error: GH001: Large files detected.\n ! [remote rejected] main -> main (pre-receive hook declined)",
                K::FileTooLarge(vec![RepoPath::new("big/a b.bin").unwrap()]),
            ),
            (
                "remote: - Push cannot contain secrets\n ! [remote rejected] main -> main (push declined due to repository rule violations)",
                K::SecretFound("- Push cannot contain secrets".into()),
            ),
        ] {
            assert_eq!(kind(text), Some(wanted), "{text}");
        }
    }
}
