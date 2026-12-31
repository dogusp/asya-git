//! Which key a passphrase is for.

use std::{
    fs::{self, File},
    io::{self, Read as _},
    path::{Path, PathBuf},
};

use base64::{
    Engine as _,
    engine::general_purpose::{STANDARD, STANDARD_NO_PAD},
};
use secrecy::zeroize::Zeroizing;
use sha2::{Digest as _, Sha256};

/// Longer than any key.
const LONGEST: u64 = 64 * 1024;
const START: &str = "-----BEGIN OPENSSH PRIVATE KEY-----";
const END: &str = "-----END OPENSSH PRIVATE KEY-----";
const MAGIC: &[u8] = b"openssh-key-v1\0";

/// A key of the user's. A remembered passphrase belongs to the fingerprint: another key can come to lie at the same path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFile {
    /// Where it lies.
    pub path: PathBuf,
    /// `SHA256:…` as `ssh-keygen -l` shows it. None if it can't be read from the file; then nothing should be remembered.
    pub fingerprint: Option<String>,
}

/// Looks at the file. Blocks.
pub(crate) fn look(path: PathBuf) -> KeyFile {
    let fingerprint = public_part(&path).map(|key| format!("SHA256:{}", STANDARD_NO_PAD.encode(Sha256::digest(&key))));
    KeyFile { path, fingerprint }
}

/// The public part of a key. OpenSSH's own format has it before the encrypted part; for the older ones it stands in the file beside it.
fn public_part(path: &Path) -> Option<Vec<u8>> {
    let content = read(path).ok()?;
    let text = std::str::from_utf8(&content).ok()?;
    if text.trim_start().starts_with(START) {
        return from_openssh(text);
    }
    let mut beside = path.as_os_str().to_owned();
    beside.push(".pub");
    let content = read(Path::new(&beside)).ok()?;
    from_public(std::str::from_utf8(&content).ok()?)
}

fn read(path: &Path) -> io::Result<Zeroizing<Vec<u8>>> {
    // A pipe would keep us waiting.
    if !fs::metadata(path)?.is_file() {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut content = Zeroizing::new(Vec::with_capacity(8 * 1024));
    File::open(path)?.take(LONGEST).read_to_end(&mut content)?;
    Ok(content)
}

/// `PROTOCOL.key` of OpenSSH: cipher, the name and options of the key derivation, the number of keys, the public key, and then what is encrypted.
fn from_openssh(text: &str) -> Option<Vec<u8>> {
    let inside = text.trim_start().strip_prefix(START)?.split_once(END)?.0;
    let inside: Zeroizing<String> = Zeroizing::new(inside.split_ascii_whitespace().collect());
    let whole = Zeroizing::new(STANDARD.decode(inside.as_bytes()).ok()?);
    let mut rest = whole.strip_prefix(MAGIC)?;
    for _ in 0..3 {
        (_, rest) = string(rest)?;
    }
    let (count, rest) = rest.split_first_chunk::<4>()?;
    if u32::from_be_bytes(*count) != 1 {
        return None;
    }
    let (key, _) = string(rest)?;
    (!key.is_empty()).then(|| key.to_vec())
}

/// `ssh-ed25519 AAAA… comment`
fn from_public(text: &str) -> Option<Vec<u8>> {
    let mut words = text.lines().next()?.split_ascii_whitespace();
    let (kind, key) = (words.next()?, STANDARD.decode(words.next()?).ok()?);
    (string(&key)?.0 == kind.as_bytes()).then_some(key)
}

fn string(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (length, rest) = bytes.split_first_chunk::<4>()?;
    rest.split_at_checked(usize::try_from(u32::from_be_bytes(*length)).ok()?)
}

#[cfg(test)]
mod tests {
    use std::process::Command;

    use proptest::prelude::*;

    use super::*;

    /// A new key made by `ssh-keygen`, and its fingerprint in the words of the same program.
    fn key(folder: &Path, format: &[&str]) -> (PathBuf, String) {
        let path = folder.join("a key");
        let made =
            Command::new("ssh-keygen").args(["-q", "-N", "made-up", "-C", "test"]).args(format).arg("-f").arg(&path).output().unwrap();
        assert!(made.status.success(), "{}", String::from_utf8_lossy(&made.stderr));
        let shown = Command::new("ssh-keygen").arg("-lf").arg(folder.join("a key.pub")).output().unwrap();
        let shown = String::from_utf8(shown.stdout).unwrap();
        (path, shown.split(' ').nth(1).unwrap().to_owned())
    }

    #[test]
    fn the_fingerprint_is_that_of_ssh_keygen() {
        for (format, needs_public) in [(&["-t", "ed25519"][..], false), (&["-t", "rsa", "-b", "2048", "-m", "PEM"], true)] {
            let folder = tempfile::tempdir().unwrap();
            let (path, wanted) = key(folder.path(), format);
            assert_eq!(look(path.clone()), KeyFile { path: path.clone(), fingerprint: Some(wanted.clone()) });
            fs::remove_file(folder.path().join("a key.pub")).unwrap();
            assert_eq!(look(path).fingerprint, (!needs_public).then_some(wanted));
        }
    }

    #[test]
    fn what_is_no_key_has_no_fingerprint() {
        let folder = tempfile::tempdir().unwrap();
        for content in ["", "nonsense", START, &format!("{START}\nAAAA\n{END}\n"), &format!("{START}\n!!\n{END}\n")] {
            let path = folder.path().join("key");
            fs::write(&path, content).unwrap();
            assert_eq!(look(path).fingerprint, None);
        }
        assert_eq!(look(folder.path().to_owned()).fingerprint, None);
        assert_eq!(look(folder.path().join("none")).fingerprint, None);
    }

    proptest! {
        #[test]
        fn nothing_breaks_it(bytes in proptest::collection::vec(any::<u8>(), 0..80)) {
            let _ = from_openssh(&format!("{START}\n{}\n{END}", STANDARD.encode([MAGIC, &bytes].concat())));
            let _ = from_public(&String::from_utf8_lossy(&bytes));
        }
    }
}
