//! Times the desktop capture path against three generations of synthetic tool folders.
//! The optional append workload changes only the largest generated transcript.
mod backup_bench;
fn main() -> backup_bench::Result<()> {
    backup_bench::run()
}
