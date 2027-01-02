//! Windows: what closes the terminal, or Ctrl+C in it, doesn't reach the app, and neither does any handle of ours.
//!
//! A pipe that somebody reads our output from ends when its last handle is closed. The app would hold one until its window closes, and `$x = asya-for-git .`
//! would wait for that. `std::process::Command` can leave the handles out too (`inherit_handles`), but it still names three of them as the input and the
//! outputs of the new program. They mean nothing there, or later a file that the app has open under the same number. So it is asked of Windows itself.
#![allow(unsafe_code, reason = "CreateProcessW is the only way to start a program with no handles at all")]

use std::{ffi::OsString, io, os::windows::ffi::OsStrExt as _, path::Path, ptr};

use windows_sys::Win32::{
    Foundation::CloseHandle,
    System::Threading::{CREATE_NEW_PROCESS_GROUP, CreateProcessW, DETACHED_PROCESS, PROCESS_INFORMATION, STARTUPINFOW},
};

use crate::quoting;

pub(crate) fn start_apart(app: &Path, words: &[OsString]) -> io::Result<()> {
    let wide = |word: &std::ffi::OsStr| word.encode_wide().collect::<Vec<u16>>();
    let app = wide(app.as_os_str());
    let words: Vec<Vec<u16>> = words.iter().map(|word| wide(word)).collect();
    let mut line = quoting::command_line(&app, &words).ok_or(io::ErrorKind::InvalidInput)?;
    let app: Vec<u16> = app.into_iter().chain([0]).collect();
    // All else is zero: no window of a certain kind, and no handles for input and output.
    let start = STARTUPINFOW { cb: u32::try_from(size_of::<STARTUPINFOW>()).map_err(io::Error::other)?, ..Default::default() };
    let mut started = PROCESS_INFORMATION::default();
    let (no_rights, inherit_handles, our_variables, our_folder) = (ptr::null(), 0, ptr::null(), ptr::null());
    // SAFETY: `app` and `line` end with a zero and live until the call is over, and `line`, which Windows may write to, is ours alone. `start` has its size
    // in it and `started` is there to be written to. The null pointers are those that the function allows.
    let is_started = unsafe {
        CreateProcessW(
            app.as_ptr(),
            line.as_mut_ptr(),
            no_rights,
            no_rights,
            inherit_handles,
            DETACHED_PROCESS | CREATE_NEW_PROCESS_GROUP,
            our_variables,
            our_folder,
            &raw const start,
            &raw mut started,
        )
    };
    if is_started == 0 {
        return Err(io::Error::last_os_error());
    }
    for handle in [started.hThread, started.hProcess] {
        // SAFETY: Windows just gave us both, nobody else has them, and each is closed once. The app goes on without them.
        unsafe { CloseHandle(handle) };
    }
    Ok(())
}
