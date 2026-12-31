//! The Mac's trash, through the file manager of Foundation: each disk has its own, and "Put Back" knows where the item was.

use std::path::Path;

use objc2_foundation::{NSError, NSFileManager, NSURL};

use super::{Done, Why, blocking};

// `FoundationErrors.h`.
const NO_SUCH_FILE: isize = 4;
const READ_NO_SUCH_FILE: isize = 260;
const READ_NO_PERMISSION: isize = 257;
const WRITE_NO_PERMISSION: isize = 513;
const WRITE_VOLUME_READ_ONLY: isize = 642;
const FEATURE_UNSUPPORTED: isize = 3328;

pub(super) async fn take(path: &Path) -> Result<Done, Why> {
    let path = path.to_owned();
    blocking(move || {
        let url = NSURL::from_file_path(&path).ok_or_else(|| Why::Other("macOS does not take this path".to_owned()))?;
        let mut now = None;
        NSFileManager::defaultManager().trashItemAtURL_resultingItemURL_error(&url, Some(&mut now)).map_err(|error| told(&error))?;
        Ok(Done::InTrash(now.and_then(|now| now.to_file_path())))
    })
    .await
}

fn told(error: &NSError) -> Why {
    let is_foundations = error.domain().to_string() == "NSCocoaErrorDomain";
    match error.code() {
        NO_SUCH_FILE | READ_NO_SUCH_FILE if is_foundations => Why::Gone,
        READ_NO_PERMISSION | WRITE_NO_PERMISSION | WRITE_VOLUME_READ_ONLY if is_foundations => Why::Denied,
        FEATURE_UNSUPPORTED if is_foundations => Why::NoTrash,
        _ => Why::Other(error.localizedDescription().to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    #[ignore = "uses the trash of whoever runs it, and takes its file out again"]
    async fn a_file_goes_and_macos_says_where_it_is() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("asya-for-git test.txt");
        std::fs::write(&file, "x").unwrap();
        let Done::InTrash(Some(now)) = take(&file).await.unwrap() else { panic!("macOS says where it is") };
        assert!(!file.exists());
        std::fs::rename(&now, folder.path().join("back")).unwrap();
        assert_eq!(std::fs::read_to_string(folder.path().join("back")).unwrap(), "x");
    }
}
