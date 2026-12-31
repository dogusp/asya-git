//! An end of the pipe that only this user may open.
//!
//! The rights name the user, and not the pipe's owner: what a program makes that runs as administrator belongs to the group of administrators,
//! and the same user's programs that do not run so are not in that group. The rights also say that the pipe is of the usual integrity. Otherwise
//! it could be that of an administrator's program, and then no usual one may write to it, whatever else is allowed.
#![allow(
    unsafe_code,
    reason = "Tokio takes a pipe's rights only as a raw pointer, and Microsoft's crate has no safe form of the calls that make them"
)]

use std::{ffi::c_void, io};

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows::{
    Win32::{
        Foundation::{HANDLE, HLOCAL, LocalFree},
        Security::{
            Authorization::{ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            GetTokenInformation, PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::Threading::{GetCurrentProcess, OpenProcessToken},
    },
    core::{HSTRING, Owned, PWSTR},
};

/// Memory that Windows gave and wants back.
struct Given(*mut c_void);

impl Drop for Given {
    fn drop(&mut self) {
        // SAFETY: every `Given` is made of what a call returned that says to free it with this one, and nothing uses it any more.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0))) };
    }
}

/// Makes an end of the pipe at `address`. With Windows' own rights every user of the computer could open it for reading, and so take the place
/// that `git` waits for.
pub(super) fn create(options: &ServerOptions, address: &str) -> io::Result<NamedPipeServer> {
    let rights = rights(&user()?)?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
        lpSecurityDescriptor: rights.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: it points to a whole SECURITY_ATTRIBUTES with a valid descriptor. Both live until the call is over, and Windows keeps a copy.
    unsafe { options.create_with_security_attributes_raw(address, (&raw mut attributes).cast::<c_void>()) }
}

/// Everything for `user`, nothing for anybody else, and nothing taken over from elsewhere.
fn rights(user: &str) -> io::Result<Given> {
    let text = HSTRING::from(format!("D:P(A;;GA;;;{user})S:(ML;;NW;;;ME)"));
    let mut rights = PSECURITY_DESCRIPTOR::default();
    // SAFETY: the text ends with a zero, and it and the place for the pointer outlive the call.
    unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(&text, SDDL_REVISION_1, &raw mut rights, None) }?;
    Ok(Given(rights.0))
}

/// The user this program runs as, as Windows writes them in rights (`S-1-5-…`).
fn user() -> io::Result<String> {
    let mut token = HANDLE::default();
    // SAFETY: the first is a constant for this program, and the place for the handle outlives the call.
    unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &raw mut token) }?;
    // SAFETY: the handle was just opened, is ours alone, and is closed once.
    let token = unsafe { Owned::new(token) };
    // A TOKEN_USER and the longest SID there is are 84 bytes. In numbers of eight bytes, so that it begins where a pointer may.
    let mut room = [0_u64; 16];
    let size = u32::try_from(size_of_val(&room)).map_err(io::Error::other)?;
    let place = room.as_mut_ptr();
    let mut length = 0;
    // SAFETY: `place` has room for `size` bytes, and both places outlive the call.
    unsafe { GetTokenInformation(*token, TokenUser, Some(place.cast::<c_void>()), size, &raw mut length) }?;
    // SAFETY: Windows wrote a TOKEN_USER there, and it begins where one may.
    let user = unsafe { place.cast::<TOKEN_USER>().read() };
    let mut text = PWSTR::null();
    // SAFETY: the SID is in `room`, which is still there, and so is the place for the pointer.
    unsafe { ConvertSidToStringSidW(user.User.Sid, &raw mut text) }?;
    let _text = Given(text.0.cast::<c_void>());
    // SAFETY: Windows wrote a text with a zero at its end, which `_text` keeps until this is over.
    unsafe { text.to_string() }.map_err(io::Error::other)
}

#[cfg(test)]
mod tests {
    use std::os::windows::io::AsRawHandle as _;

    use windows::Win32::Security::{
        Authorization::ConvertSecurityDescriptorToStringSecurityDescriptorW, DACL_SECURITY_INFORMATION, GetKernelObjectSecurity,
        LABEL_SECURITY_INFORMATION, OBJECT_SECURITY_INFORMATION,
    };

    use super::*;

    fn text_of(rights: PSECURITY_DESCRIPTOR, part: OBJECT_SECURITY_INFORMATION) -> String {
        let mut text = PWSTR::null();
        // SAFETY: the tests give valid descriptors, and the place for the pointer outlives the call.
        unsafe { ConvertSecurityDescriptorToStringSecurityDescriptorW(rights, SDDL_REVISION_1, part, &raw mut text, None) }.unwrap();
        let _text = Given(text.0.cast::<c_void>());
        // SAFETY: as in `user`.
        unsafe { text.to_string() }.unwrap()
    }

    /// What Windows says that the pipe has.
    fn read_back(pipe: &NamedPipeServer, part: OBJECT_SECURITY_INFORMATION) -> String {
        let mut room = [0_u64; 128];
        let size = u32::try_from(size_of_val(&room)).unwrap();
        let rights = PSECURITY_DESCRIPTOR(room.as_mut_ptr().cast::<c_void>());
        let mut length = 0;
        // SAFETY: the pipe is open, `rights` has room for `size` bytes, and both places outlive the call.
        unsafe { GetKernelObjectSecurity(HANDLE(pipe.as_raw_handle()), part.0, Some(rights), size, &raw mut length) }.unwrap();
        text_of(rights, part)
    }

    #[tokio::test]
    async fn every_end_is_for_this_user_alone() {
        let address = format!(r"\\.\pipe\asya-for-git-helper-test-rights-{}", std::process::id());
        let first = create(ServerOptions::new().first_pipe_instance(true), &address).unwrap();
        let second = create(&ServerOptions::new(), &address).unwrap();
        // Written by Windows from ours, as it has short names for some users. For a pipe "everything" is what it calls `FA`.
        let ours = rights(&user().unwrap()).unwrap();
        let expected = text_of(PSECURITY_DESCRIPTOR(ours.0), DACL_SECURITY_INFORMATION).replace(";GA;", ";FA;");
        assert_eq!(expected.matches('(').count(), 1, "{expected}");
        for end in [&first, &second] {
            assert_eq!(read_back(end, DACL_SECURITY_INFORMATION), expected);
            let label = read_back(end, LABEL_SECURITY_INFORMATION);
            assert!(label.contains("(ML;;NW;;;ME)"), "{label}");
        }
    }

    #[test]
    fn the_user_is_named_and_not_the_owner() {
        let user = user().unwrap();
        assert!(user.starts_with("S-1-5-"), "{user}");
        // `BUILTIN\Administrators` and the owner's rights.
        assert!(user != "S-1-5-32-544" && user != "S-1-3-4");
    }
}
