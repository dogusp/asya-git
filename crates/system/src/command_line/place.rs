//! Where the link goes.

use std::{
    ffi::OsStr,
    fs, io,
    os::unix::fs::symlink,
    path::{Path, PathBuf},
};

use super::NotInstalled;
use crate::APP_NAME;

/// Where the script lies in the app.
const SCRIPT: &str = "Contents/Resources/bin/asya-for-git";
/// Every Mac has it in its `PATH` (`/etc/paths`), though not always on its disk.
const SHARED: &str = "/usr/local/bin";

/// The script beside `program`, which is `….app/Contents/MacOS/asya-for-git`.
pub(super) fn script_of(program: &Path) -> Option<PathBuf> {
    program.ancestors().nth(3).map(|app| app.join(SCRIPT))
}

/// Where commands of the user's own go, in this order: the usual place, those in the user's own folder, and that of Homebrew, which belongs to the user on
/// a Mac with Apple's processor.
pub(super) fn folders(home: &Path) -> [PathBuf; 4] {
    [SHARED.into(), home.join(".local/bin"), home.join("bin"), "/opt/homebrew/bin".into()]
}

/// Links `script` into the first of `folders` that is in `path` and can be written to. A link of ours is renewed where it is.
#[cfg(target_os = "macos")]
pub(super) fn put(script: &Path, path: &OsStr, folders: &[PathBuf]) -> Result<PathBuf, NotInstalled> {
    put_or_ask(script, path, folders, Path::new(SHARED))
}

/// `shared` is where an administrator puts it.
fn put_or_ask(script: &Path, path: &OsStr, folders: &[PathBuf], shared: &Path) -> Result<PathBuf, NotInstalled> {
    let known: Vec<PathBuf> = std::env::split_paths(path).collect();
    let mut places: Vec<PathBuf> =
        folders.iter().filter(|folder| folder.is_absolute() && known.contains(folder)).map(|folder| folder.join(APP_NAME)).collect();
    if let Some(taken) = places.iter().find(|place| is_taken(place)) {
        return Err(NotInstalled::Taken(taken.clone()));
    }
    // A second one beside it could hide it.
    places.sort_by_key(|place| !is_ours(place));
    for place in places {
        match link(script, &place) {
            Ok(()) => return Ok(place),
            Err(error) if is_closed(&error) => {}
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => return Err(NotInstalled::Taken(place)),
            Err(error) => return Err(NotInstalled::Other(error.to_string())),
        }
    }
    // It may not be in the `PATH`, and then nobody looked there yet. The line would overwrite what is there.
    let place = shared.join(APP_NAME);
    if is_taken(&place) {
        return Err(NotInstalled::Taken(place));
    }
    // With `-n` a link that is there is replaced, also if it leads to a folder.
    let line = format!("sudo mkdir -p {} && sudo ln -sfn {} {}", quoted(shared), quoted(script), quoted(&place));
    Err(NotInstalled::NeedsAdministrator { folder: shared.to_owned(), line })
}

/// Something of somebody else has the name.
fn is_taken(place: &Path) -> bool {
    fs::symlink_metadata(place).is_ok() && !is_ours(place)
}

/// It leads into an Asya for Git, perhaps one that was moved or deleted.
fn is_ours(place: &Path) -> bool {
    fs::read_link(place).is_ok_and(|target| target.ends_with(SCRIPT))
}

/// A new one is made under its name, which fails if something came there in the meantime. Ours is renewed from another name, so that there is never a moment
/// without the command.
fn link(script: &Path, place: &Path) -> io::Result<()> {
    if !is_ours(place) {
        return symlink(script, place);
    }
    let new = place.with_file_name(format!(".{APP_NAME}-{}", std::process::id()));
    symlink(script, &new)?;
    fs::rename(&new, place).inspect_err(|_| {
        // What went wrong is told; that this is left behind would not help.
        let _ = fs::remove_file(&new);
    })
}

/// The folder is not there or not for this user. The next one may be.
fn is_closed(error: &io::Error) -> bool {
    use io::ErrorKind as K;
    matches!(error.kind(), K::NotFound | K::NotADirectory | K::PermissionDenied | K::ReadOnlyFilesystem)
}

/// For a shell, as one word.
fn quoted(path: &Path) -> String {
    format!("'{}'", path.display().to_string().replace('\'', r"'\''"))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Yard {
        _all: tempfile::TempDir,
        root: PathBuf,
        script: PathBuf,
    }

    fn yard() -> Yard {
        let all = tempfile::tempdir().unwrap();
        let root = all.path().canonicalize().unwrap();
        let script = root.join("Asya for Git.app").join(SCRIPT);
        fs::create_dir_all(script.parent().unwrap()).unwrap();
        fs::write(&script, "").unwrap();
        for folder in ["one", "two"] {
            fs::create_dir(root.join(folder)).unwrap();
        }
        Yard { _all: all, root, script }
    }

    impl Yard {
        /// Puts it with `known` in the `PATH`, and `gone`, `one` and `two` as the places.
        fn put(&self, known: &[&str]) -> Result<PathBuf, NotInstalled> {
            let path = std::env::join_paths(known.iter().map(|name| self.root.join(name))).unwrap();
            put_or_ask(&self.script, &path, &["gone", "one", "two"].map(|name| self.root.join(name)), &self.root.join("shared"))
        }
    }

    #[test]
    fn it_goes_into_the_first_folder_that_can_have_it() {
        let yard = yard();
        let place = yard.put(&["two", "gone", "one"]).unwrap();
        assert_eq!(place, yard.root.join("one/asya-for-git"));
        assert_eq!(fs::read_link(&place).unwrap(), yard.script);
        assert_eq!(fs::read_dir(yard.root.join("one")).unwrap().count(), 1, "nothing else is left");
        // Only what a terminal finds.
        assert_eq!(yard.put(&["two"]).unwrap(), yard.root.join("two/asya-for-git"));
    }

    #[test]
    fn our_own_is_renewed_where_it_is() {
        let yard = yard();
        let old = yard.root.join("two/asya-for-git");
        symlink(Path::new("/elsewhere/Asya for Git.app").join(SCRIPT), &old).unwrap();
        assert_eq!(yard.put(&["one", "two"]).unwrap(), old);
        assert_eq!(fs::read_link(&old).unwrap(), yard.script);
        assert!(!yard.root.join("one/asya-for-git").exists());
    }

    #[test]
    fn what_somebody_else_has_there_stays() {
        let yard = yard();
        let theirs = yard.root.join("two/asya-for-git");
        fs::write(&theirs, "theirs").unwrap();
        assert_eq!(yard.put(&["one", "two"]), Err(NotInstalled::Taken(theirs.clone())));
        assert_eq!(fs::read_to_string(&theirs).unwrap(), "theirs");
        assert!(!yard.root.join("one/asya-for-git").exists());
    }

    #[test]
    fn without_a_folder_there_is_a_line_for_the_terminal() {
        let yard = yard();
        for known in [&["gone"][..], &["elsewhere"]] {
            let Err(NotInstalled::NeedsAdministrator { folder, line }) = yard.put(known) else { panic!() };
            let root = yard.root.display();
            assert_eq!(folder, yard.root.join("shared"));
            let script = format!("'{root}/Asya for Git.app/Contents/Resources/bin/asya-for-git'");
            assert_eq!(line, format!("sudo mkdir -p '{root}/shared' && sudo ln -sfn {script} '{root}/shared/asya-for-git'"));
        }
        assert_eq!(quoted(Path::new("/Mara's/$(a)")), r"'/Mara'\''s/$(a)'");
    }

    #[test]
    fn no_line_overwrites_what_somebody_else_has() {
        let yard = yard();
        let theirs = yard.root.join("shared/asya-for-git");
        fs::create_dir(yard.root.join("shared")).unwrap();
        fs::write(&theirs, "theirs").unwrap();
        // Nothing in the `PATH` leads there.
        assert_eq!(yard.put(&["gone"]), Err(NotInstalled::Taken(theirs.clone())));
        // Where no administrator is needed it is in nobody's way.
        assert!(yard.put(&["one"]).is_ok());
        fs::remove_file(&theirs).unwrap();
        symlink(Path::new("/elsewhere/Asya for Git.app").join(SCRIPT), &theirs).unwrap();
        assert!(matches!(yard.put(&["gone"]), Err(NotInstalled::NeedsAdministrator { .. })), "an old one of ours may go");
    }

    #[test]
    fn what_came_there_in_the_meantime_stays() {
        let yard = yard();
        let place = yard.root.join("one/asya-for-git");
        fs::write(&place, "theirs").unwrap();
        assert_eq!(link(&yard.script, &place).unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(fs::read_to_string(&place).unwrap(), "theirs");
    }

    #[test]
    fn the_script_is_in_the_app_of_the_program() {
        let found = script_of(Path::new("/Applications/Asya for Git.app/Contents/MacOS/asya-for-git"));
        assert_eq!(found.as_deref(), Some(Path::new("/Applications/Asya for Git.app/Contents/Resources/bin/asya-for-git")));
        assert!(folders(Path::new("/Users/mara")).contains(&"/Users/mara/.local/bin".into()));
    }
}
