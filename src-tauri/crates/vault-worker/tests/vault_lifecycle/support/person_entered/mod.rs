//! An independent inventory of what a person can enter. Each probe writes through the
//! desktop service and reads the durable result. Schema coverage lives in census.rs.
//! Operation drivers own the sessions, passwords and the lifetime of each synthetic device.
mod agent;
mod browsing;
mod capture;
mod census;
mod operations;
mod released;
mod settings;

use serde::de::DeserializeOwned;
use serde_json::{Value, json};
use vault_worker::VaultSession;

fn request<T: DeserializeOwned>(value: Value) -> T {
    serde_json::from_value(value).expect("valid desktop request")
}

fn events() -> vault_worker::data_kinds::backups::Events {
    std::sync::Arc::new(|_, _| {})
}

#[derive(Clone, Copy)]
struct Sample {
    label: &'static str,
    second: bool,
}
impl Sample {
    fn mark(self, field: &str) -> String {
        format!("{field}-{}", self.label)
    }
}

type Probe = fn(&VaultSession, Option<Sample>) -> Value;

#[derive(Clone, Copy)]
enum Outcome {
    Source,
    InitialPassword,
    ChangedPassword,
    Plaintext,
    Historical,
    Local,
    Empty,
    Merge,
    MovePassword,
    ReviewFolders,
}

use Outcome::*;

#[derive(Clone, Copy)]
enum Operation {
    Reopen,
    Password,
    Encrypt,
    Decrypt,
    Restore,
    MoveEmpty,
    MovePopulated,
    Rejoin,
    Release,
    Wipe,
}

struct Entry {
    name: &'static str,
    probe: Probe,
    cells: [Outcome; 10],
}
impl Entry {
    fn after(&self, operation: Operation) -> Outcome {
        self.cells[operation as usize]
    }
}
const fn row(name: &'static str, probe: Probe, cells: [Outcome; 10]) -> Entry {
    Entry { name, probe, cells }
}

// Source is the written value (the saved copy or the donor when installing). Local means the
// live destination. Empty means the untouched installation's value. Merge gives local keys
// precedence. Historical uses the released fixture's recorded values. A setup draft can
// only be written before initialization, which consumes it before any live archive operation.
#[rustfmt::skip]
const REGISTRY: &[Entry] = &[
    // Entry and desktop probe                           Reopen, Password,        Encrypt,         Decrypt,   Restore,       MoveEmpty,    MovePopulated, Rejoin, Release,    Wipe
    row("encryption",          settings::encryption,     [Source, ChangedPassword, InitialPassword, Plaintext, Local,         MovePassword, MovePassword,  Source, Historical, Empty]),
    row("onboarding",          settings::draft,          [Empty,  Empty,           Empty,           Empty,     Empty,         Empty,        Empty,         Empty,  Empty,      Empty]),
    row("import-labels",       browsing::import_labels,  [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("browsing-files",      browsing::browsing_files, [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("stars",               browsing::stars,          [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("notes",               browsing::notes,          [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("tags",                browsing::tags,           [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("categories",          browsing::categories,     [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Empty,      Empty]),
    row("rules",               browsing::rules,          [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Empty,      Empty]),
    row("ask",                 browsing::ask,            [Source, Source,          Source,          Source,    Local,         Source,       Merge,         Source, Historical, Empty]),
    row("run-dismissal",       browsing::run_dismissal,  [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Empty,      Empty]),
    row("queue-dismissal",     browsing::queue_dismissal, [Source, Source,          Source,          Source,    Source,        Empty,        Empty,         Source, Empty,      Empty]),
    row("settings",            settings::portable,       [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("schedule",            settings::schedule,       [Source, Source,          Source,          Source,    Source,        Source,       Source,        Source, Historical, Empty]),
    row("installed-schedule",  settings::installed_schedule, [Source, Source,          Source,          Source,    Local,         Empty,        Local,         Source, Empty,      Empty]),
    row("keychain-choice",     settings::keychain,       [Source, Source,          Source,          Source,    Local,         Empty,        Local,         Source, Historical, Empty]),
    row("provider-key",        settings::secret,         [Source, Source,          Source,          Source,    Local,         Empty,        Local,         Source, Empty,      Empty]),
    row("app-lock",            settings::lock,           [Source, Source,          Source,          Source,    Local,         Empty,        Local,         Source, Historical, Empty]),
    row("capture",             capture::grant,           [Source, Source,          Source,          Source,    Local,         Empty,        ReviewFolders, Source, Empty,      Empty]),
    row("agent-dismissal",     capture::dismissals,      [Source, Source,          Source,          Source,    Local,         Source,       Merge,         Source, Empty,      Empty]),
    row("hints",               settings::hints,          [Source, Source,          Source,          Source,    Local,         Empty,        Local,         Source, Empty,      Empty]),
    row("viewer",              settings::viewer,         [Source, Source,          Source,          Source,    Local,         Empty,        Local,         Source, Empty,      Empty]),
    row("projects",            agent::projects,          [Source, Source,          Source,          Source,    Local,         Source,       Merge,         Source, Empty,      Empty]),
    row("project-undo",        agent::undo,              [Source, Source,          Source,          Source,    Local,         Source,       Empty,         Source, Empty,      Empty]),
    row("conversation-marks",  agent::marks,             [Source, Source,          Source,          Source,    Local,         Source,       Merge,         Source, Empty,      Empty]),
    row("insights",            agent::insights,          [Source, Source,          Source,          Source,    Local,         Source,       Local,         Source, Empty,      Empty]),
];

fn strings(s: &VaultSession, db: vault_store::Db, sql: &'static str) -> Value {
    json!(
        s.vault()
            .unwrap()
            .store()
            .read(db, move |tx| tx.query(sql, (), |r| Ok(r.get::<String>(0)?)))
            .unwrap()
    )
}
