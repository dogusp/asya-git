//! An end of the pipe that this user alone may open.
#![allow(
    unsafe_code,
    reason = "Tokio takes the rights of a pipe only as a raw pointer, and Microsoft's crate has no safe form of the calls that make them"
)]

use std::{ffi::c_void, io};

use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows::{
    Win32::{
        Foundation::{HLOCAL, LocalFree},
        Security::{
            Authorization::{ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1},
            PSECURITY_DESCRIPTOR, SECURITY_ATTRIBUTES,
        },
    },
    core::w,
};

/// The rights, freed when dropped.
struct Rights(PSECURITY_DESCRIPTOR);

impl Rights {
    fn of_the_owner() -> io::Result<Self> {
        let mut rights = PSECURITY_DESCRIPTOR::default();
        // Nothing is inherited, and everything is allowed to the owner of the pipe, who is the user that opens it. Everybody else has no line.
        let text = w!("D:P(A;;GA;;;OW)");
        // SAFETY: the text ends with a zero and is never freed, and `rights` is a place for the pointer that outlives the call.
        unsafe { ConvertStringSecurityDescriptorToSecurityDescriptorW(text, SDDL_REVISION_1, &raw mut rights, None) }?;
        Ok(Self(rights))
    }
}

impl Drop for Rights {
    fn drop(&mut self) {
        // SAFETY: Windows gave the memory for this descriptor and wants it back with this call. Nothing uses it any more.
        let _ = unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

/// Without rights of our own everybody on the computer could open the pipe for reading, and take a place that `git` waits for.
pub(super) fn create(options: &ServerOptions, path: &str) -> io::Result<NamedPipeServer> {
    let rights = Rights::of_the_owner()?;
    let mut attributes = SECURITY_ATTRIBUTES {
        nLength: u32::try_from(size_of::<SECURITY_ATTRIBUTES>()).map_err(io::Error::other)?,
        lpSecurityDescriptor: rights.0.0,
        bInheritHandle: false.into(),
    };
    // SAFETY: the pointer is to a whole SECURITY_ATTRIBUTES with a valid descriptor. Both live until the call is over, and Windows keeps a copy.
    unsafe { options.create_with_security_attributes_raw(path, (&raw mut attributes).cast::<c_void>()) }
}
