//! Opens an archive the way unlocking does, the key from the password and then the
//! databases, and says how long each took. It exists to profile the open (`perf record`,
//! `samply`) without the app around it. An open marks interrupted runs and finishes a
//! pending schema update, so run it on a copy of an archive you care about.
//!
//! Usage: `open-time [times]`. The archive is the one PathKeep would open (`CHB_PROJECT_ROOT`
//! names another root); an encrypted archive reads its password from `PATHKEEP_PASSWORD`.
use std::{env, process, time::Instant};

use vault_core::{ArchiveMode, Vault, config::load_config, config::project_paths};

fn main() {
    if let Err(error) = run() {
        eprintln!("{error:#}");
        process::exit(1);
    }
}

fn run() -> anyhow::Result<()> {
    let times = env::args().nth(1).map(|n| n.parse::<u32>()).transpose()?.unwrap_or(1);
    let paths = project_paths()?;
    for _ in 0..times {
        let config = load_config(&paths)?;
        let started = Instant::now();
        let key = if config.archive_mode == ArchiveMode::Encrypted {
            let password = env::var("PATHKEEP_PASSWORD").map_err(|_| {
                anyhow::anyhow!("set PATHKEEP_PASSWORD to open an encrypted archive")
            })?;
            Some(Vault::unlock_data_key(&paths, &password)?)
        } else {
            None
        };
        let key_done = started.elapsed();
        let vault = Vault::open_owned(paths.clone(), config, key.as_ref(), None)?;
        let open_done = started.elapsed();
        vault.close()?;
        println!(
            "key {} ms, open {} ms, close {} ms",
            key_done.as_millis(),
            (open_done - key_done).as_millis(),
            (started.elapsed() - open_done).as_millis()
        );
    }
    Ok(())
}
