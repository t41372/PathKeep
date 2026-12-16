//! Responsibilities: client CLI output and process exit codes.
//! Not responsible for: opening databases or executing worker business logic.
//! Failure modes: stdout lock deadlocks MCP; errors return success. Tests: owner_client.
//!
//! This binary deliberately depends on `vault-worker`, not the Tauri desktop
//! shell. Native schedulers can therefore execute it directly and observe its
//! real process exit status while the database owner stays in the background.
//!
//! On Windows a released build is a window program, not a console one: Task Scheduler would open
//! a console window on the desktop at every automatic backup. Callers that read its output (an
//! MCP client, the release checks) hand it pipes, which it writes to either way.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(test))]
fn main() {
    if vault_build::print_if_requested(vault_build::BinaryKind::Worker) {
        return;
    }
    use std::io::Write;

    let arguments = std::env::args().skip(1).collect::<Vec<_>>();
    let result = vault_worker::run_worker_cli(&arguments).and_then(|payload| {
        let stdout = std::io::stdout();
        let mut writer = stdout.lock();
        writeln!(writer, "{payload}")?;
        Ok(())
    });
    if let Err(error) = result {
        eprintln!("{error:?}");
        std::process::exit(1);
    }
}
