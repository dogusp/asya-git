//! Remotes.

use asya_for_git_model::{Failure, Remote, RemoteAddress, RemoteName};

use crate::{
    Repository,
    bytes::{self, Malformed},
};

impl Repository {
    /// The remotes in the order of the configuration, with the addresses git really uses: `url.<base>.insteadOf` is followed.
    ///
    /// # Errors
    /// If git fails.
    pub async fn remotes(&self) -> Result<Vec<Remote>, Failure> {
        let mut remotes = Vec::new();
        for (name, has_url) in self.remote_names().await? {
            // Without an address git says the name again, which is none.
            let fetch = if has_url { self.address(&name, false).await? } else { None };
            let push = self.address(&name, true).await?.filter(|push| fetch.as_ref() != Some(push));
            remotes.push(Remote { name, fetch, push });
        }
        Ok(remotes)
    }

    /// Their names, and whether each has an address to fetch from.
    pub(crate) async fn remote_names(&self) -> Result<Vec<(RemoteName, bool)>, Failure> {
        // 1: there is none.
        let answer = self.command("config").options(&["-z", "--get-regexp", r"^remote\..*\.(url|pushurl)$"]).done_with(&[0, 1]).await?;
        Ok(parse_names(&answer.stdout)?)
    }

    async fn address(&self, name: &RemoteName, push: bool) -> Result<Option<RemoteAddress>, Failure> {
        let command = self.command("remote").option("get-url");
        let command = if push { command.option("--push") } else { command };
        Ok(parse_address(&command.value(name).done().await?.stdout))
    }
}

/// `remote.<name>.url LF address NUL`: each name once, and whether it has an address to fetch from. Names Git itself refuses are left out.
pub(super) fn parse_names(answer: &[u8]) -> Result<Vec<(RemoteName, bool)>, Malformed> {
    let mut names: Vec<(RemoteName, bool)> = Vec::new();
    for record in bytes::records(answer, 1)? {
        let key = bytes::split_once(record[0], b'\n').map_or(record[0], |(key, _)| key);
        let rest = key.strip_prefix(b"remote.").ok_or(Malformed("the setting of a remote"))?;
        let (name, url) = match (rest.strip_suffix(b".url"), rest.strip_suffix(b".pushurl")) {
            (Some(name), _) => (name, true),
            (None, Some(name)) => (name, false),
            (None, None) => return Err(Malformed("the setting of a remote")),
        };
        let Ok(name) = RemoteName::new(name) else { continue };
        match names.iter_mut().find(|(known, _)| *known == name) {
            Some((_, has_url)) => *has_url |= url,
            None => names.push((name, url)),
        }
    }
    Ok(names)
}

/// The first address. None if it is one this app does not open.
pub(super) fn parse_address(answer: &[u8]) -> Option<RemoteAddress> {
    let line = answer.split(|&byte| byte == b'\n').next()?;
    RemoteAddress::parse(std::str::from_utf8(line).ok()?).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    #[test]
    fn names_are_read_once() {
        let answer = b"remote.origin.url\nhttps://git.example/a\0remote.origin.pushurl\nx\0remote.a.b.url\ny\0remote.up.pushurl\nz\0remote.-x.url\ny\0";
        let names: Vec<_> = parse_names(answer).unwrap().into_iter().map(|(name, url)| (name.to_string(), url)).collect();
        assert_eq!(names, [("origin".to_owned(), true), ("a.b".to_owned(), true), ("up".to_owned(), false)]);
        assert_eq!(parse_names(b"").unwrap(), []);
        assert!(parse_names(b"user.name\nx\0").is_err());
    }

    #[test]
    fn addresses_we_do_not_open_are_none() {
        assert_eq!(parse_address(b"https://u:p@git.example/a\n").unwrap().to_git(), "https://git.example/a");
        assert_eq!(parse_address(b"ext::sh -c x\n"), None);
        assert_eq!(parse_address(b"\n"), None);
    }

    proptest! {
        #[test]
        fn nothing_breaks_them(bytes in proptest::collection::vec(any::<u8>(), 0..60), text in "(remote\\.[a-z.]{0,4}\\.(url|pushurl)\n[a-z:/@]{0,9}\\x00){0,3}") {
            let _ = (parse_names(&bytes), parse_address(&bytes), parse_address(text.as_bytes()));
            prop_assert!(parse_names(text.as_bytes()).is_ok());
        }
    }
}
