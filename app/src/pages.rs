//! The pages of the app itself: its source, its guide, and where problems are reported. All of them are in its repository, whose address stands in
//! `Cargo.toml` and nowhere else.

use asya_for_git_system::open;

use crate::{desk, notices};

/// The source.
pub(crate) const SOURCE: &str = env!("CARGO_PKG_REPOSITORY");
/// Where problems are reported.
pub(crate) const PROBLEMS: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/issues/new");
/// The guide: `docs/GUIDE.md`, as the service shows it.
pub(crate) const GUIDE: &str = concat!(env!("CARGO_PKG_REPOSITORY"), "/blob/main/docs/GUIDE.md");

/// Opens one in the browser, and says if that did not work. It needs no repository and no sign-in.
pub(crate) fn show(address: String) {
    desk::spawn(async move {
        if let Err(error) = open::link(&address, None).await {
            notices::trouble("The page could not be opened.", &error.to_string());
        }
    });
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn they_are_all_in_the_repository_of_the_app() {
        for page in [SOURCE, PROBLEMS, GUIDE] {
            assert!(page.starts_with("https://") && page.starts_with(SOURCE) && !page.contains("//issues"), "{page}");
        }
    }

    #[test]
    fn the_guide_is_there() {
        let (_, file) = GUIDE.split_once("/blob/main/").unwrap();
        assert!(Path::new(env!("CARGO_MANIFEST_DIR")).join("..").join(file).is_file(), "the menu opens {file}, which nobody wrote");
    }
}
