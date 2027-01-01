//! Windows: git and all it starts in one job object.

use std::path::Path;

use process_wrap::tokio::{ChildWrapper, CommandWrap, CreationFlags, JobObject};
use tokio::process::Command;

/// `CREATE_NO_WINDOW` of the Windows API: no black window for a program of the console.
const NO_WINDOW: u32 = 0x0800_0000;

pub(crate) fn prepare(command: Command) -> CommandWrap {
    let mut command = CommandWrap::from(command);
    command.wrap(CreationFlags(NO_WINDOW)).wrap(JobObject);
    command
}

/// Windows has no signal for a program without a window or a console shared with us, so there is nothing to wait for.
pub(crate) fn ask_to_end(_child: &dyn ChildWrapper) -> bool {
    false
}

/// Nothing was asked to end, so there is nothing to wait for here either.
pub(crate) fn is_any_left(_group: u32) -> bool {
    true
}

/// Git leaves nothing of its own at work here: whatever it started stood in the job object and was ended with it.
pub(crate) fn runs(_number: u32) -> bool {
    false
}

/// Windows knows programs by their names, but a hook has none of those endings: Git for Windows reads its first line instead.
pub(crate) fn is_program(file: &Path) -> bool {
    file.is_file()
}
