//! Addresses of remotes, taken apart in one place.

use std::fmt;

use url::Url;

/// How a remote is reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Transport {
    /// `https://`
    Https,
    /// `http://`: everybody on the way can read it.
    Http,
    /// `ssh://` or `user@host:path`.
    Ssh,
    /// A folder on this computer.
    Local,
}

/// The address of a remote. A password in it is dropped when it is read and is never shown or kept.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct RemoteAddress {
    transport: Transport,
    user: Option<String>,
    host: String,
    port: Option<u16>,
    path: String,
    scp: bool,
    had_secret: bool,
}

/// Why an address is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AddressError {
    /// It is empty or can't be read.
    #[error("this is not the address of a repository")]
    Unreadable,
    /// It has no host or no path.
    #[error("the address is not complete")]
    Incomplete,
    /// It asks for a protocol that could start a program or that nobody uses.
    #[error("addresses of the kind {0:?} are not opened")]
    Protocol(String),
    /// Host, user or path start with a hyphen: a program would take them for an option.
    #[error("the address could be taken for an option of a program")]
    Option,
}

impl RemoteAddress {
    /// Reads an address as `git` would: `https://`, `http://`, `ssh://`, `user@host:path`, `file://` or a folder.
    ///
    /// # Errors
    /// If it is of another kind, incomplete, or could be taken for an option.
    pub fn parse(text: &str) -> Result<Self, AddressError> {
        let text = text.trim();
        if text.is_empty() || text.chars().any(char::is_control) {
            return Err(AddressError::Unreadable);
        }
        if text.starts_with('-') {
            return Err(AddressError::Option);
        }
        if let Some((scheme, _)) = text.split_once("://") {
            return Self::from_url(scheme, text);
        }
        // `ext::sh -c …` and every other helper: `<name>::<address>`.
        if let Some((helper, _)) = text.split_once("::")
            && !helper.is_empty()
            && helper.bytes().all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
        {
            return Err(AddressError::Protocol(helper.to_owned()));
        }
        if cfg!(windows) && has_drive(text) {
            return Ok(Self::local(text));
        }
        match Self::from_scp(text) {
            Some(address) => address,
            None => Ok(Self::local(text)),
        }
    }

    fn local(path: &str) -> Self {
        Self {
            transport: Transport::Local,
            user: None,
            host: String::new(),
            port: None,
            path: path.to_owned(),
            scp: false,
            had_secret: false,
        }
    }

    fn from_url(scheme: &str, text: &str) -> Result<Self, AddressError> {
        let transport = match scheme.to_ascii_lowercase().as_str() {
            "https" => Transport::Https,
            "http" => Transport::Http,
            "ssh" | "git+ssh" | "ssh+git" => Transport::Ssh,
            "file" => {
                let url = Url::parse(text).map_err(|_| AddressError::Unreadable)?;
                let path = url.to_file_path().map_err(|()| AddressError::Unreadable)?;
                // `%0A` is a line break only now, after the address itself was looked at.
                return path.to_str().filter(|path| !path.contains(char::is_control)).map(Self::local).ok_or(AddressError::Unreadable);
            }
            other => return Err(AddressError::Protocol(other.to_owned())),
        };
        let url = Url::parse(text).map_err(|_| AddressError::Unreadable)?;
        let host = url.host_str().filter(|host| !host.is_empty()).ok_or(AddressError::Incomplete)?;
        let path = url.path();
        if path.trim_matches('/').is_empty() {
            return Err(AddressError::Incomplete);
        }
        let user = decoded(url.username()).ok_or(AddressError::Unreadable)?;
        // Git reads every `%2F` of an SSH address before it looks for the host: `ssh://one.example%2Fx@two.example/a` leads to one.example. What means
        // another host there than here is no address.
        let moves_the_host = |part: char| part.is_whitespace() || "/\\:?#%[]".contains(part);
        if transport == Transport::Ssh && (host.contains('%') || user.contains(moves_the_host)) {
            return Err(AddressError::Unreadable);
        }
        // Over HTTP a name before the `@` can itself be a token, so only SSH keeps it.
        let keeps_user = transport == Transport::Ssh;
        let had_secret = url.password().is_some() || (!keeps_user && !user.is_empty());
        Self {
            transport,
            user: (keeps_user && !user.is_empty()).then_some(user),
            host: host.to_ascii_lowercase(),
            port: url.port(),
            path: path.to_owned(),
            scp: false,
            had_secret,
        }
        .checked()
    }

    /// `user@host:path`: a colon before the first slash. None for a folder.
    fn from_scp(text: &str) -> Option<Result<Self, AddressError>> {
        let (before, path) = if let Some(rest) = text.find('[').filter(|&at| at == 0 || text[..at].ends_with('@')).map(|at| &text[at..]) {
            // `[::1]:path`
            let end = rest.find("]:")?;
            let at = text.len() - rest.len() + end + 1;
            (&text[..at], &text[at + 1..])
        } else {
            text.split_once(':')?
        };
        if before.contains('/') {
            return None;
        }
        let (user, host) = match before.rsplit_once('@') {
            Some((user, host)) => (Some(user), host),
            None => (None, before),
        };
        if host.is_empty() || path.is_empty() || user == Some("") {
            return Some(Err(AddressError::Incomplete));
        }
        if host.contains(char::is_whitespace) || user.is_some_and(|user| user.contains(char::is_whitespace)) {
            return Some(Err(AddressError::Unreadable));
        }
        let (user, had_secret) = match user.and_then(|user| user.split_once(':')) {
            Some(("", _)) => return Some(Err(AddressError::Incomplete)),
            Some((name, _)) => (Some(name), true),
            None => (user, false),
        };
        Some(
            Self {
                transport: Transport::Ssh,
                user: user.map(str::to_owned),
                host: host.to_ascii_lowercase(),
                port: None,
                path: path.to_owned(),
                scp: true,
                had_secret,
            }
            .checked(),
        )
    }

    fn checked(self) -> Result<Self, AddressError> {
        let option = |text: &str| text.starts_with('-');
        if option(&self.host) || option(&self.path) || self.user.as_deref().is_some_and(option) {
            return Err(AddressError::Option);
        }
        Ok(self)
    }

    /// How it is reached.
    #[must_use]
    pub fn transport(&self) -> Transport {
        self.transport
    }

    /// The host in small letters, an IPv6 address in its brackets. None for a folder.
    #[must_use]
    pub fn host(&self) -> Option<&str> {
        (self.transport != Transport::Local).then_some(self.host.as_str())
    }

    /// The port, if it is not the usual one.
    #[must_use]
    pub fn port(&self) -> Option<u16> {
        self.port
    }

    /// The path as it stands in the address.
    pub(crate) fn path(&self) -> &str {
        &self.path
    }

    /// The user at the host, with SSH only.
    #[must_use]
    pub fn user(&self) -> Option<&str> {
        self.user.as_deref()
    }

    /// Whether a name or password stood in the address. The user is told, as it stands in the repository's configuration in plain text.
    #[must_use]
    pub fn had_secret(&self) -> bool {
        self.had_secret
    }

    /// The parts of the path that name the repository, decoded and without `.git`: `["harbour-team", "lighthouse", "lamp-control"]`. Empty for a
    /// folder and for a path that is not text.
    #[must_use]
    pub fn repository(&self) -> Vec<String> {
        if self.transport == Transport::Local {
            return Vec::new();
        }
        let path = if self.scp { Some(self.path.clone()) } else { decoded(&self.path) };
        let Some(path) = path else { return Vec::new() };
        let path = path.trim_matches('/');
        let path = path.strip_suffix(".git").unwrap_or(path);
        path.split('/').filter(|part| !part.is_empty()).map(str::to_owned).collect()
    }

    /// The name a clone's folder gets.
    #[must_use]
    pub fn folder_name(&self) -> Option<String> {
        let last = if self.transport == Transport::Local {
            let path = self.path.trim_end_matches(['/', '\\']);
            let path = path.strip_suffix("/.git").unwrap_or(path);
            path.rsplit(['/', '\\']).next()?.trim_end_matches(".git").to_owned()
        } else {
            self.repository().pop()?
        };
        (!last.is_empty() && last != "." && last != ".." && !last.contains(['/', '\\', ':', '\0'])).then_some(last)
    }

    /// Whether both lead to the same repository, however they are written: HTTPS or SSH, with or without `.git`, in other capitals.
    #[must_use]
    pub fn same_repository(&self, other: &Self) -> bool {
        if self.transport == Transport::Local || other.transport == Transport::Local {
            return self.transport == other.transport && self.path == other.path;
        }
        let small = |address: &Self| address.repository().iter().map(|part| part.to_lowercase()).collect::<Vec<_>>();
        self.host == other.host && small(self) == small(other)
    }

    /// The address for `git`, without any password.
    #[must_use]
    pub fn to_git(&self) -> String {
        let user = self.user.as_ref().map(|user| format!("{user}@")).unwrap_or_default();
        let port = self.port.map(|port| format!(":{port}")).unwrap_or_default();
        match self.transport {
            Transport::Local => self.path.clone(),
            Transport::Ssh if self.scp => format!("{user}{}:{}", self.host, self.path),
            Transport::Ssh => format!("ssh://{user}{}{port}{}", self.host, self.path),
            Transport::Https => format!("https://{}{port}{}", self.host, self.path),
            Transport::Http => format!("http://{}{port}{}", self.host, self.path),
        }
    }
}

/// `C:` at the start.
fn has_drive(text: &str) -> bool {
    let bytes = text.as_bytes();
    bytes.len() >= 2 && bytes[0].is_ascii_alphabetic() && bytes[1] == b':'
}

/// Text with its `%41` read. None if one is broken or the result is no text or has a control character.
fn decoded(text: &str) -> Option<String> {
    let mut out = Vec::with_capacity(text.len());
    let mut bytes = text.bytes();
    while let Some(byte) = bytes.next() {
        if byte == b'%' {
            let digits = [bytes.next()?, bytes.next()?];
            let digit = |b: u8| char::from(b).to_digit(16);
            out.push(u8::try_from(digit(digits[0])? * 16 + digit(digits[1])?).ok()?);
        } else {
            out.push(byte);
        }
    }
    String::from_utf8(out).ok().filter(|text| !text.chars().any(char::is_control))
}

impl fmt::Display for RemoteAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.to_git())
    }
}

impl fmt::Debug for RemoteAddress {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "RemoteAddress({self})")
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn read(text: &str) -> RemoteAddress {
        RemoteAddress::parse(text).unwrap()
    }

    #[test]
    fn the_same_repository_in_every_form() {
        let https = read("https://gitlab.example/harbour-team/lighthouse/lamp-control.git");
        for text in [
            "https://gitlab.example/harbour-team/lighthouse/lamp-control",
            "https://GitLab.example/Harbour-Team/lighthouse/lamp-control/",
            "git@gitlab.example:harbour-team/lighthouse/lamp-control.git",
            "ssh://git@gitlab.example:2222/harbour-team/lighthouse/lamp-control.git",
        ] {
            assert!(https.same_repository(&read(text)), "{text}");
        }
        assert_eq!(https.repository(), ["harbour-team", "lighthouse", "lamp-control"]);
        assert!(!https.same_repository(&read("https://gitlab.example/harbour-team/lighthouse")));
        assert!(!https.same_repository(&read("https://other.example/harbour-team/lighthouse/lamp-control")));
    }

    #[test]
    fn a_line_break_hides_in_no_folder() {
        for text in ["file:///boats/a%0Ab", "file:///boats/a%1B%5B2J", "file:///boats/%7F"] {
            assert!(matches!(RemoteAddress::parse(text), Err(AddressError::Unreadable)), "{text}");
        }
    }

    #[test]
    fn git_goes_to_the_host_that_is_shown() {
        for text in [
            "ssh://one.example%2Fx@two.example/a/b",
            "ssh://one.example%2fx@two.example/a/b",
            "ssh://a%252Fx@two.example/a/b",
            "ssh://a%3Fx@two.example/a/b",
            "ssh://a%3A22@two.example/a/b",
            "ssh://one.example%2Ftwo.example/a/b",
            "ssh://%2DoProxyCommand=x/a/b",
        ] {
            assert!(matches!(RemoteAddress::parse(text), Err(AddressError::Unreadable)), "{text}");
        }
        let of_a_domain = read("ssh://mara%40boats@two.example/a/b");
        assert_eq!((of_a_domain.host(), of_a_domain.user()), (Some("two.example"), Some("mara@boats")));
        assert_eq!(read(&of_a_domain.to_git()), of_a_domain);
    }

    #[test]
    fn a_password_without_a_name_is_incomplete() {
        for text in [":secret@[::1]:a/b", "@[::1]:a/b", "@git.example:a/b"] {
            assert!(matches!(RemoteAddress::parse(text), Err(AddressError::Incomplete)), "{text}");
        }
    }

    #[test]
    fn parts_are_known() {
        let ssh = read("ssh://git@git.example:7999/boats/paper.git");
        assert_eq!((ssh.transport(), ssh.host(), ssh.port(), ssh.user()), (Transport::Ssh, Some("git.example"), Some(7999), Some("git")));
        assert_eq!(ssh.to_git(), "ssh://git@git.example:7999/boats/paper.git");
        let scp = read("git@git.example:boats/paper.git");
        assert_eq!(scp.to_git(), "git@git.example:boats/paper.git");
        assert_eq!(scp.folder_name().as_deref(), Some("paper"));
        assert_eq!(read("https://git.example:443/a/b").port(), None);
        assert_eq!(read("[::1]:boats/paper").host(), Some("[::1]"));
        assert_eq!(read("git@[::1]:boats/paper").user(), Some("git"));
    }

    #[test]
    fn a_secret_is_dropped() {
        for text in ["https://alex:ghp_secret@git.example/a/b.git", "https://ghp_secret@git.example/a/b.git"] {
            let address = read(text);
            assert!(address.had_secret());
            assert_eq!(address.to_git(), "https://git.example/a/b.git");
            assert!(!format!("{address} {address:?}").contains("secret"));
        }
        assert!(!read("git@git.example:a/b").had_secret());
    }

    #[test]
    fn what_could_start_a_program_is_refused() {
        for text in ["ext::sh -c touch% /tmp/x", "fd::17", "git://git.example/a", "ftp://git.example/a", "javascript://a/b"] {
            assert!(matches!(RemoteAddress::parse(text), Err(AddressError::Protocol(_))), "{text}");
        }
        for text in [
            "--upload-pack=x",
            "-oProxyCommand=x:a",
            "ssh://-oProxyCommand=x/a",
            "git@-oProxyCommand=x:a",
            "git@git.example:-x",
            "ssh://-x@git.example/a",
        ] {
            assert!(matches!(RemoteAddress::parse(text), Err(AddressError::Option | AddressError::Unreadable)), "{text}");
        }
    }

    #[test]
    fn what_is_not_whole_is_refused() {
        for text in ["", "  ", "https://", "https://git.example", "https://git.example/", "git@:a", "git@git.example:", "a\nb"] {
            assert!(RemoteAddress::parse(text).is_err(), "{text:?}");
        }
    }

    #[test]
    fn folders() {
        let folder = read("/srv/git/paper.git");
        assert_eq!((folder.transport(), folder.host()), (Transport::Local, None));
        assert_eq!(folder.folder_name().as_deref(), Some("paper"));
        assert_eq!(read("./a:b").transport(), Transport::Local);
        assert_eq!(read("../boats").folder_name().as_deref(), Some("boats"));
        assert_eq!(read("..").folder_name(), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_drive_is_no_host() {
        assert_eq!(read(r"C:\boats\paper").transport(), Transport::Local);
        assert_eq!(read(r"C:\boats\paper").folder_name().as_deref(), Some("paper"));
    }

    #[test]
    fn coded_characters_are_read() {
        assert_eq!(read("https://git.example/a%20b/c").repository(), ["a b", "c"]);
        assert!(read("https://git.example/a%00b/c").repository().is_empty());
        assert_eq!(read("https://git.example/a/b%2Fc").folder_name().as_deref(), Some("c"));
    }

    proptest! {
        #[test]
        fn nothing_breaks_it_and_nothing_becomes_an_option(text in ".{0,60}") {
            if let Ok(address) = RemoteAddress::parse(&text) {
                let written = address.to_git();
                prop_assert!(!written.starts_with('-'));
                prop_assert!(!address.host().is_some_and(|host| host.starts_with('-')));
                if let Some(name) = address.folder_name() {
                    prop_assert!(name != ".." && !name.contains('/'));
                }
            }
        }

        #[test]
        fn what_is_written_is_read_again(host in "[a-z]{1,8}\\.example", owner in "[a-z0-9-]{1,8}", name in "[a-z0-9._]{1,8}") {
            prop_assume!(!owner.starts_with('-') && !name.starts_with('.') && !name.to_lowercase().ends_with(".git"));
            for text in [format!("https://{host}/{owner}/{name}"), format!("git@{host}:{owner}/{name}.git")] {
                let address = read(&text);
                prop_assert_eq!(address.repository(), [owner.clone(), name.clone()]);
                prop_assert_eq!(read(&address.to_git()), address);
            }
        }
    }
}
