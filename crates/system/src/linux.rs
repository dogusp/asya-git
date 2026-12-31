//! What the Linux parts share: the session bus, the desktop portal's way of answering, and paths as addresses.

pub(crate) mod portal;
#[cfg(test)]
pub(crate) mod test_bus;

use std::{fmt::Write as _, os::unix::ffi::OsStrExt as _, path::Path, sync::OnceLock, time::Duration};

/// How long a service of the desktop may take to answer a call. Questions to the user are waited for apart from this.
const CALL_LIMIT: Duration = Duration::from_secs(20);

/// Whether this program runs in Flatpak's sandbox. Flatpak itself puts the file there.
pub(crate) fn is_flatpak() -> bool {
    static ANSWER: OnceLock<bool> = OnceLock::new();
    *ANSWER.get_or_init(|| Path::new("/.flatpak-info").exists())
}

/// A connection to the user's session bus.
pub(crate) async fn session_bus() -> zbus::Result<zbus::Connection> {
    session_builder().build().await
}

/// The same before it is connected, for who offers something on it.
pub(crate) fn session_builder() -> zbus::connection::Builder<'static> {
    zbus::connection::Builder::session().method_timeout(CALL_LIMIT)
}

/// Whether an error of D-Bus means that nobody offers the service, or that there is no bus at all.
pub(crate) fn is_absent(error: &zbus::Error) -> bool {
    use zbus::fdo::Error as Fdo;
    match error {
        zbus::Error::FDO(error) => matches!(
            **error,
            Fdo::ServiceUnknown(_)
                | Fdo::NameHasNoOwner(_)
                | Fdo::UnknownObject(_)
                | Fdo::UnknownInterface(_)
                | Fdo::UnknownMethod(_)
                | Fdo::SpawnServiceNotFound(_)
                | Fdo::SpawnExecFailed(_)
                | Fdo::SpawnChildExited(_)
        ),
        zbus::Error::Address(_) | zbus::Error::Handshake(_) => true,
        // Whoever takes too long is there.
        zbus::Error::InputOutput(error) => error.kind() != std::io::ErrorKind::TimedOut,
        _ => false,
    }
}

/// The `file://` address of a whole path: every byte but the unreserved ones of RFC 3986 and `/` as a number.
pub(crate) fn file_address(path: &Path) -> String {
    format!("file://{}", escaped(path))
}

/// The bytes of a path as an address, or the trash's own notes, writes them.
pub(crate) fn escaped(path: &Path) -> String {
    let mut text = String::new();
    for &byte in path.as_os_str().as_bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~/".contains(&byte) {
            text.push(char::from(byte));
        } else {
            // Writing to a string does not fail.
            let _ = write!(text, "%{byte:02X}");
        }
    }
    text
}

#[cfg(test)]
mod tests {
    use std::{ffi::OsString, os::unix::ffi::OsStringExt as _, path::PathBuf};

    use proptest::prelude::*;

    use super::*;

    #[test]
    fn a_path_becomes_an_address() {
        assert_eq!(file_address(Path::new("/home/a b/100%#?ü.txt")), "file:///home/a%20b/100%25%23%3F%C3%BC.txt");
    }

    #[test]
    fn a_missing_service_is_told_from_one_that_fails() {
        use zbus::fdo::Error as Fdo;
        let fdo = |error| is_absent(&zbus::Error::FDO(Box::new(error)));
        assert!(fdo(Fdo::ServiceUnknown(String::new())) && fdo(Fdo::SpawnChildExited(String::new())));
        assert!(!fdo(Fdo::AccessDenied(String::new())) && !fdo(Fdo::NoReply(String::new())));
        let io = |kind: std::io::ErrorKind| is_absent(&zbus::Error::from(std::io::Error::from(kind)));
        assert!(io(std::io::ErrorKind::NotFound) && !io(std::io::ErrorKind::TimedOut));
        assert!(is_absent(&zbus::Error::Address(String::new())) && !is_absent(&zbus::Error::InvalidReply));
    }

    proptest! {
        #[test]
        fn every_path_survives_its_address(bytes in proptest::collection::vec(any::<u8>(), 0..60)) {
            let path = PathBuf::from(OsString::from_vec([b"/", bytes.as_slice()].concat()));
            let address = file_address(&path);
            prop_assert!(address.bytes().all(|byte| byte.is_ascii_graphic()));
            let mut rest = address.strip_prefix("file://").unwrap().bytes();
            let mut decoded = Vec::new();
            while let Some(byte) = rest.next() {
                decoded.push(if byte == b'%' {
                    let digits = [rest.next().unwrap(), rest.next().unwrap()];
                    u8::from_str_radix(std::str::from_utf8(&digits).unwrap(), 16).unwrap()
                } else {
                    byte
                });
            }
            prop_assert_eq!(decoded, path.as_os_str().as_bytes());
        }
    }
}
