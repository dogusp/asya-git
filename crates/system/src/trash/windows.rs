//! The Recycle Bin, through the shell's own interface, so that "Restore" knows where an item was.
//!
//! What is too large for the bin, or lies on a disk without one, the shell would delete for good. It says before each item which of the two it is
//! about to do, and is stopped there.
#![allow(unsafe_code, reason = "the Recycle Bin is reached only through COM, which Microsoft's crate has no safe calls for")]
#![allow(clippy::inline_always, clippy::ref_as_ptr, reason = "what `implement` writes")]

use std::{
    os::windows::ffi::OsStrExt as _,
    path::Path,
    sync::{Arc, Mutex, PoisonError},
};

use tokio::sync::oneshot;
use windows::Win32::{
    Foundation::{E_ABORT, E_FAIL},
    System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance, CoInitializeEx, CoUninitialize,
    },
    UI::Shell::{
        COPYENGINE_E_ACCESS_DENIED_DEST, COPYENGINE_E_ACCESS_DENIED_SRC, COPYENGINE_E_ACCESSDENIED_READONLY,
        COPYENGINE_E_NEWFILE_NAME_TOO_LONG, COPYENGINE_E_NEWFOLDER_NAME_TOO_LONG, COPYENGINE_E_PATH_NOT_FOUND_SRC,
        COPYENGINE_E_PATH_TOO_DEEP_DEST, COPYENGINE_E_PATH_TOO_DEEP_SRC, COPYENGINE_E_RECYCLE_BIN_NOT_FOUND,
        COPYENGINE_E_RECYCLE_FORCE_NUKE, COPYENGINE_E_RECYCLE_PATH_TOO_LONG, COPYENGINE_E_RECYCLE_SIZE_TOO_BIG,
        COPYENGINE_E_REQUIRES_ELEVATION, COPYENGINE_E_SHARING_VIOLATION_DEST, COPYENGINE_E_SHARING_VIOLATION_SRC, FILEOPERATION_FLAGS,
        FOF_ALLOWUNDO, FOF_NO_UI, FOFX_EARLYFAILURE, FOFX_RECYCLEONDELETE, FileOperation, IFileOperation, IFileOperationProgressSink,
        IFileOperationProgressSink_Impl, IShellItem, SHCreateItemFromParsingName, TSF_DELETE_RECYCLE_IF_POSSIBLE,
    },
};
use windows_core::{HRESULT, PCWSTR, Ref, Result as ComResult, implement};

use super::{Done, Why};
use crate::programs::here::plain;

/// The shell takes no longer path into the bin, in units of UTF-16.
const LONGEST: usize = 259;

/// Names that the shell, unlike the disk, takes for a device.
const DEVICES: [&str; 6] = ["CON", "PRN", "AUX", "NUL", "CONIN$", "CONOUT$"];

pub(super) async fn take(own: &Path) -> Result<Done, Why> {
    let path = for_the_shell(own).ok_or(Why::NoTrash)?;
    let (answer, answered) = oneshot::channel();
    let own = own.to_owned();
    // A thread of its own, because this kind of COM belongs to a thread. No time limit: what the shell still does afterwards would not be known.
    std::thread::Builder::new()
        .name("recycle bin".to_owned())
        .spawn(move || {
            // Nobody may wait for it any more.
            let _ = answer.send(recycle(&path, || own.symlink_metadata().is_ok()));
        })
        .map_err(|error| Why::Other(error.to_string()))?;
    answered.await.unwrap_or_else(|_| Err(Why::Other("the move to the Recycle Bin broke off".to_owned())))
}

/// `path` as the shell reads it, with the zero at its end. `None` for one that it would take for another, or not take at all.
fn for_the_shell(path: &Path) -> Option<Vec<u16>> {
    let path = plain(path);
    let mut text: Vec<u16> =
        path.as_os_str().encode_wide().map(|unit| if unit == u16::from(b'/') { u16::from(b'\\') } else { unit }).collect();
    let is_long_form = path.to_str().is_none_or(|path| path.starts_with(r"\\?\") || path.starts_with(r"\\.\"));
    // The first two are the disk and its root.
    let are_usual = path.iter().skip(2).all(|name| name.to_str().is_some_and(is_usual));
    if is_long_form || !are_usual || text.len() > LONGEST || text.contains(&0) {
        return None;
    }
    text.push(0);
    Some(text)
}

/// Whether the shell keeps a name as it is. It cuts dots and spaces off its end, and a disk made by WSL has names that Windows does not know.
fn is_usual(name: &str) -> bool {
    let stem = name.split('.').next().unwrap_or_default().trim_end().to_uppercase();
    let is_port = stem.strip_prefix("COM").or_else(|| stem.strip_prefix("LPT")).is_some_and(|number| {
        let mut letters = number.chars();
        letters.next().is_some_and(|letter| "0123456789¹²³".contains(letter)) && letters.next().is_none()
    });
    !name.ends_with(['.', ' ']) && !name.contains([':', '*', '?', '"', '<', '>', '|']) && !is_port && !DEVICES.contains(&stem.as_str())
}

/// COM on this thread, until it is dropped.
struct Com;

impl Com {
    fn start() -> ComResult<Self> {
        // SAFETY: nothing used COM on this thread before, so its kind can still be chosen.
        unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) }.ok()?;
        Ok(Self)
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: it belongs to the `CoInitializeEx` that succeeded on this thread, and every object made since is gone.
        unsafe { CoUninitialize() };
    }
}

/// What the shell said of the item after its turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Said {
    Nothing,
    InTheBin,
    /// It is done, and there is nothing in the bin.
    Deleted,
    Failed,
}

/// `has_new_item`: whether the shell named the item in the bin that it is now. Only that says that it is in there.
fn said(result: HRESULT, has_new_item: bool) -> Said {
    match (result.is_ok(), has_new_item) {
        (true, true) => Said::InTheBin,
        (true, false) => Said::Deleted,
        (false, _) => Said::Failed,
    }
}

/// What the shell's side and ours tell each other, from object to object.
#[derive(Debug)]
struct Heard {
    /// It would have deleted the item for good, and was stopped.
    is_refused: bool,
    said: Said,
}

fn recycle(path: &[u16], is_there: impl Fn() -> bool) -> Result<Done, Why> {
    let heard = Arc::new(Mutex::new(Heard { is_refused: false, said: Said::Nothing }));
    let result = Com::start().and_then(|_com| ask_the_shell(path, Arc::clone(&heard)));
    let heard = heard.lock().unwrap_or_else(PoisonError::into_inner);
    outcome(&heard, result.map_err(|error| error.code()), is_there)
}

/// What became of the item. `is_there` looks whether it still is where it was: some of the shell's answers are no errors and mean that nothing
/// was done.
fn outcome(heard: &Heard, result: Result<(), HRESULT>, is_there: impl Fn() -> bool) -> Result<Done, Why> {
    match (heard.said, result) {
        (Said::Deleted, _) if !is_there() => Ok(Done::Deleted),
        (Said::InTheBin, _) => Ok(Done::InTrash(None)),
        _ if heard.is_refused => Err(Why::NoTrash),
        (_, Err(code)) => Err(refusal(code)),
        (_, Ok(())) => Err(Why::Other("Windows did not move it to the Recycle Bin".to_owned())),
    }
}

fn ask_the_shell(path: &[u16], heard: Arc<Mutex<Heard>>) -> ComResult<()> {
    let sink: IFileOperationProgressSink = Sink { heard }.into();
    let flags = FOF_ALLOWUNDO | FOF_NO_UI | FILEOPERATION_FLAGS(FOFX_RECYCLEONDELETE.0 | FOFX_EARLYFAILURE.0);
    // SAFETY: COM runs on this thread for longer than this function. `path` ends with a zero (`for_the_shell`) and outlives the call that reads
    // it; the rest are objects that count who holds them.
    unsafe {
        let shell: IFileOperation = CoCreateInstance(&FileOperation, None, CLSCTX_INPROC_SERVER)?;
        shell.SetOperationFlags(flags)?;
        let item: IShellItem = SHCreateItemFromParsingName(PCWSTR(path.as_ptr()), None)?;
        shell.DeleteItem(&item, &sink)?;
        shell.PerformOperations()?;
        if shell.GetAnyOperationsAborted()?.as_bool() {
            return Err(E_ABORT.into());
        }
    }
    Ok(())
}

/// Why the shell did not take an item.
fn refusal(code: HRESULT) -> Why {
    match code {
        COPYENGINE_E_SHARING_VIOLATION_SRC | COPYENGINE_E_SHARING_VIOLATION_DEST => Why::InUse,
        COPYENGINE_E_ACCESS_DENIED_SRC
        | COPYENGINE_E_ACCESS_DENIED_DEST
        | COPYENGINE_E_ACCESSDENIED_READONLY
        | COPYENGINE_E_REQUIRES_ELEVATION => Why::Denied,
        COPYENGINE_E_PATH_NOT_FOUND_SRC => Why::Gone,
        COPYENGINE_E_RECYCLE_FORCE_NUKE
        | COPYENGINE_E_RECYCLE_SIZE_TOO_BIG
        | COPYENGINE_E_RECYCLE_PATH_TOO_LONG
        | COPYENGINE_E_RECYCLE_BIN_NOT_FOUND
        | COPYENGINE_E_PATH_TOO_DEEP_SRC
        | COPYENGINE_E_PATH_TOO_DEEP_DEST
        | COPYENGINE_E_NEWFILE_NAME_TOO_LONG
        | COPYENGINE_E_NEWFOLDER_NAME_TOO_LONG => Why::NoTrash,
        HRESULT(code) => other(code.cast_unsigned()),
    }
}

/// Errors of Windows itself come with `0x8007` before their number (`winerror.h`).
fn other(code: u32) -> Why {
    if code >> 16 != 0x8007 {
        return Why::Other(format!("Windows answered with error {code:#010X}"));
    }
    match code & 0xFFFF {
        2 | 3 => Why::Gone,
        5 | 19 => Why::Denied,
        32 | 33 => Why::InUse,
        // `ERROR_FILENAME_EXCED_RANGE`
        206 => Why::NoTrash,
        code => Why::Other(std::io::Error::from_raw_os_error(code.cast_signed()).to_string()),
    }
}

/// Is asked by the shell before and after each step.
#[implement(IFileOperationProgressSink)]
struct Sink {
    heard: Arc<Mutex<Heard>>,
}

#[allow(non_snake_case, reason = "the interface's own names")]
impl IFileOperationProgressSink_Impl for Sink_Impl {
    fn PreDeleteItem(&self, flags: u32, _: Ref<'_, IShellItem>) -> ComResult<()> {
        if flags & TSF_DELETE_RECYCLE_IF_POSSIBLE.0.cast_unsigned() == 0 {
            self.heard.lock().unwrap_or_else(PoisonError::into_inner).is_refused = true;
            return Err(E_ABORT.into());
        }
        Ok(())
    }

    fn PostDeleteItem(&self, _: u32, _: Ref<'_, IShellItem>, result: HRESULT, new: Ref<'_, IShellItem>) -> ComResult<()> {
        self.heard.lock().unwrap_or_else(PoisonError::into_inner).said = said(result, !new.is_null());
        Ok(())
    }

    fn StartOperations(&self) -> ComResult<()> {
        Ok(())
    }

    fn FinishOperations(&self, _: HRESULT) -> ComResult<()> {
        Ok(())
    }

    fn UpdateProgress(&self, _: u32, _: u32) -> ComResult<()> {
        Ok(())
    }

    fn ResetTimer(&self) -> ComResult<()> {
        Ok(())
    }

    fn PauseTimer(&self) -> ComResult<()> {
        Ok(())
    }

    fn ResumeTimer(&self) -> ComResult<()> {
        Ok(())
    }

    // Nothing else was asked for.
    fn PreRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> ComResult<()> {
        Err(E_FAIL.into())
    }

    fn PostRenameItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR, _: HRESULT, _: Ref<'_, IShellItem>) -> ComResult<()> {
        Ok(())
    }

    fn PreMoveItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR) -> ComResult<()> {
        Err(E_FAIL.into())
    }

    fn PostMoveItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PreCopyItem(&self, _: u32, _: Ref<'_, IShellItem>, _: Ref<'_, IShellItem>, _: &PCWSTR) -> ComResult<()> {
        Err(E_FAIL.into())
    }

    fn PostCopyItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }

    fn PreNewItem(&self, _: u32, _: Ref<'_, IShellItem>, _: &PCWSTR) -> ComResult<()> {
        Err(E_FAIL.into())
    }

    fn PostNewItem(
        &self,
        _: u32,
        _: Ref<'_, IShellItem>,
        _: &PCWSTR,
        _: &PCWSTR,
        _: u32,
        _: HRESULT,
        _: Ref<'_, IShellItem>,
    ) -> ComResult<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_the_shell_would_take_for_something_else_stays() {
        for path in [
            r"\\?\C:\a\b.",
            r"\\?\C:\a \b",
            r"\\?\C:\a\nul",
            r"\\?\C:\a\NUL .txt",
            r"\\?\C:\a\com1.txt",
            r"\\?\C:\a\b:c",
            r"\\?\Volume{1}\a",
            r"\\.\C:\a",
        ] {
            assert_eq!(for_the_shell(Path::new(path)), None, "{path}");
        }
        assert_eq!(for_the_shell(Path::new(&format!(r"C:\{}", "x".repeat(300)))), None);
        for (path, shown) in [(r"\\?\C:\a\b", "C:\\a\\b\0"), ("C:/a/com.txt", "C:\\a\\com.txt\0"), (r"C:\a\com10", "C:\\a\\com10\0")] {
            assert_eq!(for_the_shell(Path::new(path)), Some(shown.encode_utf16().collect()), "{path}");
        }
    }

    #[test]
    fn answers_of_the_shell_are_sorted() {
        let of = |code: u32| refusal(HRESULT(code.cast_signed()));
        // The numbers of `sherrors.h`.
        for code in [0x8027_0027, 0x8027_0028, 0x8007_0020] {
            assert_eq!(of(code), Why::InUse, "{code:#X}");
        }
        for code in [0x8027_0036, 0x8027_0037, 0x8027_0038, 0x8027_003A, 0x8007_00CE] {
            assert_eq!(of(code), Why::NoTrash, "{code:#X}");
        }
        assert_eq!(of(0x8027_0021), Why::Denied);
        assert_eq!(of(0x8027_0023), Why::Gone);
        assert!(matches!(of(0x8027_0000), Why::Other(_)));
        assert_eq!(of(0x8007_0002), Why::Gone);
        assert_eq!(of(0x8007_0005), Why::Denied);
        assert!(matches!(of(0x8000_4005), Why::Other(_)));
    }

    #[test]
    fn done_without_an_item_in_the_bin_is_deleted_for_good() {
        let ok = HRESULT(0);
        assert_eq!(said(ok, true), Said::InTheBin);
        assert_eq!(said(ok, false), Said::Deleted);
        assert_eq!(said(COPYENGINE_E_SHARING_VIOLATION_SRC, false), Said::Failed);
        let of = |said, is_refused, result, is_there: bool| outcome(&Heard { is_refused, said }, result, || is_there);
        assert_eq!(of(Said::InTheBin, false, Ok(()), false), Ok(Done::InTrash(None)));
        assert_eq!(of(Said::Deleted, false, Ok(()), false), Ok(Done::Deleted));
        // An error that came later does not bring it back.
        assert_eq!(of(Said::Deleted, false, Err(E_ABORT), false), Ok(Done::Deleted));
        assert!(matches!(of(Said::Deleted, false, Ok(()), true), Err(Why::Other(_))));
        assert_eq!(of(Said::Nothing, true, Err(E_ABORT), true), Err(Why::NoTrash));
        assert_eq!(of(Said::Failed, false, Err(COPYENGINE_E_SHARING_VIOLATION_SRC), true), Err(Why::InUse));
        assert!(matches!(of(Said::Nothing, false, Ok(()), true), Err(Why::Other(_))));
    }

    #[tokio::test]
    #[ignore = "leaves a file in the Recycle Bin of whoever runs it"]
    async fn a_file_goes_to_the_bin() {
        let folder = tempfile::tempdir().unwrap();
        let file = folder.path().join("asya-for-git test.txt");
        std::fs::write(&file, "x").unwrap();
        assert_eq!(take(&file).await, Ok(Done::InTrash(None)));
        assert!(!file.exists());
    }
}
