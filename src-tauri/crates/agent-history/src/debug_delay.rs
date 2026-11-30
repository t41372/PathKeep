//! Debug-only pacing lets desktop tests observe and cancel real capture and export jobs.
use crate::{Error, Result};
use std::time::{Duration, Instant};
use vault_store::CancelToken;

pub(super) fn configured(name: &str) -> Duration {
    if cfg!(debug_assertions) {
        let micros = std::env::var(name).ok().and_then(|s| s.parse::<u64>().ok()).unwrap_or(0);
        Duration::from_micros(micros)
    } else {
        Duration::ZERO
    }
}

/// Waits `total` by the clock, in sleeps of at most 10 ms so a cancel is seen soon. Counting the
/// sleeps instead did not: macOS stretches a background app's short sleeps (timer coalescing, as
/// `ExportPace` in vault-core says). On GitHub's Macs a file paced at 0.3 s by thirty 10 ms sleeps
/// took 1.2 to 1.7 s, its thread asleep in every sample, so a test's first backup outlasted the
/// test and the tests after it found it still running.
pub(super) fn wait(total: Duration, cancel: &CancelToken) -> Result<()> {
    let deadline = Instant::now() + total;
    let mut left = total;
    while !left.is_zero() {
        cancel.check().map_err(|_| Error::Cancelled)?;
        std::thread::sleep(left.min(Duration::from_millis(10)));
        left = deadline.saturating_duration_since(Instant::now());
    }
    Ok(())
}
