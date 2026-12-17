//! Responsibilities: time the steps of an archive open for one log line, so an unlock that
//! feels slow says which step took the time (the long-term measurements read the same line).
//! Not responsible for: deciding anything from the times, or timing work the open leaves
//! running in the background.

use std::fmt;
use std::time::Instant;

pub(super) struct Laps {
    started: Instant,
    last: Instant,
    steps: Vec<(&'static str, u128)>,
}

impl Laps {
    pub(super) fn start() -> Self {
        let now = Instant::now();
        Self { started: now, last: now, steps: Vec::new() }
    }

    /// Ends the step called `name` now; the next step starts here.
    pub(super) fn end(&mut self, name: &'static str) {
        let now = Instant::now();
        self.steps.push((name, now.duration_since(self.last).as_millis()));
        self.last = now;
    }
}

impl fmt::Display for Laps {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} ms", self.last.duration_since(self.started).as_millis())?;
        for (name, ms) in &self.steps {
            write!(f, ", {name} {ms} ms")?;
        }
        Ok(())
    }
}
