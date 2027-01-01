//! An address from a repository's configuration, the clipboard or a link in the browser. What is handed to git is never an option, and reading it again
//! gives the same.

#![no_main]

use asya_for_git_model::{Host, RemoteAddress, Transport};
use asya_for_git_system::single::Request;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|text: &str| {
    let _ = Host::parse(text);
    let _ = Request::from_address(text);
    let Ok(address) = RemoteAddress::parse(text) else { return };
    let _ = (address.repository(), address.folder_name(), address.host(), address.port());
    let given = address.to_git();
    assert!(!given.starts_with('-'), "an option: {given:?}");
    // A folder can have any name, also one that begins or ends with a space, which is not read from a text again.
    if address.transport() == Transport::Local {
        return;
    }
    let again = RemoteAddress::parse(&given).expect("what we give to git is an address");
    assert_eq!(again.to_git(), given);
    assert_eq!((again.host(), again.port(), again.user()), (address.host(), address.port(), address.user()), "another place: {given:?}");
});
