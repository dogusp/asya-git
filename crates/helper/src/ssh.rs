//! Which `ssh` will run, as far as it matters here: whether it says when a server asks.

/// The `ssh` a run may start.
///
/// With `keyboard-interactive` a server words the question itself. Since OpenSSH 8.5 `ssh` puts `(user@host) ` before it (`sshconnect2.c`,
/// `input_userauth_info_req`; not yet in 8.4). An older one hands on the bare words, and "Enter passphrase for key '/`home/mara/.ssh/id_ed25519`': "
/// can come from the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Ssh {
    /// There is none, so no server can ask through it.
    Missing,
    /// OpenSSH.
    Version {
        /// `10` of 10.2
        major: u32,
        /// `2` of 10.2
        minor: u32,
    },
    /// Another program, or nobody knows. It is trusted as little as an old one.
    #[default]
    Unknown,
}

impl Ssh {
    /// Reads what `ssh -V` writes into its error output: `OpenSSH_10.2p1 Debian-3, OpenSSL 3.5.4`, `OpenSSH_for_Windows_9.5p2, LibreSSL
    /// 3.8.2`. For a run that only signs, this is the `ssh` beside `ssh-keygen`.
    #[must_use]
    pub fn read(text: &str) -> Self {
        let version = |line: &str| {
            let rest = line.strip_prefix("OpenSSH_")?;
            let (major, rest) = rest.strip_prefix("for_Windows_").unwrap_or(rest).split_once('.')?;
            let end = rest.find(|letter: char| !letter.is_ascii_digit()).unwrap_or(rest.len());
            Some(Self::Version { major: major.parse().ok()?, minor: rest[..end].parse().ok()? })
        };
        text.lines().find_map(version).unwrap_or_default()
    }

    /// Whether a question without a server's name before it comes from `ssh` itself.
    pub(crate) fn names_the_server(self) -> bool {
        match self {
            Self::Missing => true,
            Self::Version { major, minor } => (major, minor) >= (8, 5),
            Self::Unknown => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn versions_of_every_system() {
        for (text, major, minor, names) in [
            ("OpenSSH_10.7p2, OpenSSL 4.0.4 1 Dec 2026\n", 10, 7, true),
            ("OpenSSH_9.2p1 Debian-2+deb12u3, OpenSSL 3.0.14 4 Jun 2024", 9, 2, true),
            ("OpenSSH_for_Windows_9.5p2, LibreSSL 3.8.2", 9, 5, true),
            ("OpenSSH_for_Windows_8.1p1, LibreSSL 3.0.2", 8, 1, false),
            ("a warning\r\nOpenSSH_8.5p1, LibreSSL 3.2.3", 8, 5, true),
            ("OpenSSH_8.4p1 Debian-5, OpenSSL 1.1.1w", 8, 4, false),
            ("OpenSSH_8.0p1, OpenSSL 1.1.1k  FIPS 25 Mar 2021", 8, 0, false),
        ] {
            let ssh = Ssh::read(text);
            assert_eq!((ssh, ssh.names_the_server()), (Ssh::Version { major, minor }, names), "{text}");
        }
    }

    #[test]
    fn what_is_not_known_is_not_trusted() {
        for text in ["", "plink: Release 0.81", "OpenSSH_", "OpenSSH_x.5", "OpenSSH_9", "My OpenSSH_9.9", "OpenSSH_99999999999.1"] {
            assert_eq!(Ssh::read(text), Ssh::Unknown, "{text}");
        }
        assert!(!Ssh::Unknown.names_the_server() && Ssh::Missing.names_the_server());
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(text in "(OpenSSH_)?.{0,30}") {
            let _ = Ssh::read(&text);
        }
    }
}
