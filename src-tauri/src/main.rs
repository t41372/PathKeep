//! Thin binary entrypoint for the desktop crate.
//!
//! `src/lib.rs` owns the real application logic. This file only translates the
//! library result into an OS exit code.
//!
//! On Windows a released build is a window program, not a console one: started from the Start
//! menu, a console program gets a console window of its own beside the app, and closing that
//! window ends PathKeep. Its worker mode still writes to the pipes a caller gives it. Debug
//! builds keep the console for their log output.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(test))]
/// Runs the desktop entrypoint and exits non-zero on startup failure.
fn main() {
    if vault_build::print_if_requested(vault_build::BinaryKind::Desktop) {
        return;
    }
    if let Err(error) = pathkeep_desktop::entrypoint() {
        eprintln!("{error:?}");
        std::process::exit(1);
    }
}
