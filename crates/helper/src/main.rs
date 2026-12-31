//! `asya-for-git-helper`: what `git` and `ssh` start when they need a sign-in or an answer. Everything it does is in [`program`].

// Without a console of its own, or a window would flash up at each question.
#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::ExitCode;

use asya_for_git_helper::program;

fn main() -> ExitCode {
    program::main()
}
