//! Names of branches, tags, remotes and files. One that was taken never stands as an option on a command line, and a suggested name is a valid one.

#![no_main]

use asya_for_git_model::{BranchName, ObjectId, RefName, RemoteName, RepoPath, TagName};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(name) = BranchName::new(bytes) {
        assert!(!name.as_bytes().starts_with(b"-"));
        assert_eq!(name.to_ref().branch().as_ref(), Some(&name));
    }
    if let Ok(name) = TagName::new(bytes) {
        assert!(!name.as_bytes().starts_with(b"-"));
        assert_eq!(name.to_ref().tag().as_ref(), Some(&name));
    }
    if let Ok(name) = RemoteName::new(bytes) {
        assert!(!name.as_bytes().starts_with(b"-"));
    }
    let _ = RefName::new(bytes);
    if let Ok(path) = RepoPath::new(bytes) {
        // Git puts a slash after a folder, which is not part of its name.
        assert_eq!(path.as_bytes(), bytes.strip_suffix(b"/").unwrap_or(bytes));
        assert!(!bytes.starts_with(b"/") && !bytes.contains(&0));
        let _ = (path.file_name(), path.folder(), path.extension(), path.has_hidden_characters());
    }
    if let Ok(text) = std::str::from_utf8(bytes) {
        let _ = ObjectId::parse(text);
        if let Some(name) = BranchName::suggested(text) {
            assert!(BranchName::new(name.as_bytes()).is_ok());
        }
    }
});
