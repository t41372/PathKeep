//! Starting another program without a console window flashing up on Windows.
//!
//! PathKeep and its worker are window programs on Windows, so they have no console. A console
//! program one of them starts gets a console window of its own: `git` for the audit history on
//! every backup, `schtasks` for the backup schedule on every unlock, `cmd` to open a link. The
//! window pops up over whatever the user is doing and closes again. `CREATE_NO_WINDOW` runs the
//! program with no console at all; what it prints still comes back through the pipes `output()`
//! sets up. A window program, such as Explorer or a browser, ignores the flag.
//!
//! Every program PathKeep starts goes through [`command`]. `tests/started_programs.rs` in the
//! desktop crate fails on a `Command::new` anywhere else in the app's code.
//!
//! Responsibilities: the `Command` PathKeep starts another program with.
//! Not responsible for: which program runs, or the background app the CLI starts detached
//! (`vault-owner-ipc`'s `launch.rs`), which `DETACHED_PROCESS` already keeps without a console.

use std::{ffi::OsStr, process::Command};

/// `Command::new`, except that on Windows the program gets no console window.
pub fn command(program: impl AsRef<OsStr>) -> Command {
    let mut command = Command::new(program);
    without_console(&mut command);
    command
}

#[cfg(windows)]
fn without_console(command: &mut Command) {
    use std::os::windows::process::CommandExt;
    // `CREATE_NO_WINDOW`, one of the Windows process creation flags.
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    command.creation_flags(CREATE_NO_WINDOW);
}

#[cfg(not(windows))]
fn without_console(_: &mut Command) {}
