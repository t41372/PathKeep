//! Compile this example in a v0.5.0 checkout. Its owner IPC has no import command.
//! The handoff test calls the released importer directly once the released desktop exits.
//!
//! Copy to src-tauri/crates/vault-core/examples/reimport-takeout-v05.rs in that checkout,
//! build with cargo build -p vault-core --example reimport-takeout-v05, and set
//! PATHKEEP_TEST_V05_IMPORT to the resulting executable.
use std::path::PathBuf;
use vault_core::{TakeoutRequest, Vault, import_takeout, load_config, project_paths_with_root};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args_os().skip(1);
    let root = PathBuf::from(args.next().expect("handoff root"));
    let export = PathBuf::from(args.next().expect("Takeout export"));
    let paths = project_paths_with_root(&root);
    let config = load_config(&paths)?;
    let vault = Vault::open(paths, config, None)?;
    let request = TakeoutRequest { source_path: export.display().to_string(), dry_run: false };
    let report = import_takeout(&vault, &request)?;
    assert_eq!((report.imported_items, report.duplicate_items), (0, 2));
    Ok(())
}
