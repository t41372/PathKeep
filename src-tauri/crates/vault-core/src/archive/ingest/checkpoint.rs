//! Responsibilities: retain a staged browser checkpoint and its Turso provenance.
//! Not responsible for: live-file staging, whole-archive snapshots or scheduling.
//! Failure modes: a failed copy advances checkpoint time; ledger points at missing
//! bytes; multi-profile checkpoints collide. Tests: ingest core and backup suites.

use super::{parser::Watermark, *};
use vault_store::{Db, Priority, params};

pub(super) fn create_checkpoint(
    vault: &crate::Vault,
    run_id: i64,
    snapshot: &ProfileSnapshot,
    hash: &str,
    watermark: &Watermark,
) -> Result<()> {
    let reason = if watermark.last_schema_hash.as_deref() != Some(hash) {
        "source-schema-changed"
    } else {
        "periodic-checkpoint"
    };
    let checkpoints = &vault.paths().raw_snapshots_dir;
    let profile_dir = checkpoints.join(filesystem_safe_path_segment(&snapshot.profile.profile_id));
    let dir = profile_dir.join(format!("{}-{run_id}", now_rfc3339().replace(':', "-")));
    fs::create_dir_all(&dir)?;
    let mut copied = Vec::new();
    let mut bytes = 0;
    for (source, name) in std::iter::once((&snapshot.history_path, "History"))
        .chain(snapshot.favicons_path.as_ref().map(|p| (p, "Favicons")))
    {
        let target = dir.join(name);
        bytes += fs::copy(source, &target)?;
        crate::durable_io::fsync_file_durably(&target)?;
        copied.push((name, file_sha256_hex(&target)?));
    }
    crate::durable_io::fsync_dir(&dir)?;
    crate::durable_io::fsync_dir(&profile_dir)?;
    // A retry can find a profile directory created by an earlier, unflushed attempt.
    crate::durable_io::fsync_dir(checkpoints)?;
    copied.sort_unstable();
    let checksum = sha256_hex(&serde_json::to_vec(&copied)?);
    let path = dir.display().to_string();
    vault.store().write(Db::Archive,Priority::Batch,move |s| {
        s.execute("INSERT INTO snapshots(run_id,file_path,file_size,checksum,reason,created_at) VALUES(?1,?2,?3,?4,?5,?6)",
            params![run_id,path,bytes as i64,checksum,reason,now_rfc3339()])?;
        crate::archive::totals::add(s, "snapshots", 1)?;
        Ok(())
    })?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Vault, test_support::store::Probe};

    fn staged(vault: &Vault) -> ProfileSnapshot {
        crate::config::ensure_paths(vault.paths()).unwrap();
        let dir = tempfile::tempdir().unwrap();
        let chrome = crate::archive::tests::seed_chrome_fixture(dir.path());
        let mut roots = crate::chrome::BrowserRoots::default();
        roots.add("chrome", "native", chrome);
        let profile = crate::discover_profiles(None, roots).unwrap().profiles.pop().unwrap();
        crate::chrome::stage_profile_snapshot(vault.paths(), &profile).unwrap().snapshot
    }

    #[test]
    fn checkpoint_durability_hashes_members_independently_of_the_copy_path() {
        let first = Vault::open_temp().unwrap();
        let second = Vault::open_temp().unwrap();
        let snapshot = staged(&first);
        let checksum = |v: &Vault| {
            let run = crate::archive::write_runs::start(v, "backup", "manual", &[]).unwrap();
            create_checkpoint(v, run, &snapshot, "schema", &Default::default()).unwrap();
            Probe::new(v)
                .query_row("SELECT checksum FROM snapshots", (), |r| Ok(r.get::<String>(0)?))
                .unwrap()
        };
        assert_eq!(checksum(&first), checksum(&second));
    }

    #[cfg(unix)]
    #[test]
    fn checkpoint_durability_flush_failures_leave_ledger_and_time_unadvanced() {
        for preceding_barriers in 0..5 {
            let vault = Vault::open_temp().unwrap();
            let snapshot = staged(&vault);
            let run = crate::archive::write_runs::start(&vault, "backup", "manual", &[]).unwrap();
            let mut faults = vec![None; preceding_barriers];
            faults.push(Some(libc::EIO));
            crate::durable_io::inject_fsync_faults(faults);
            let result = process_profile_snapshot(
                &vault,
                run,
                &snapshot,
                true,
                true,
                &vault_store::CancelToken::new(),
                None,
            );
            crate::durable_io::inject_fsync_faults(vec![]);
            assert!(result.is_err(), "checkpoint acknowledged failed barrier {preceding_barriers}");
            let ledger = Probe::new(&vault)
                .query_row(
                    "SELECT (SELECT COUNT(*) FROM snapshots),
                (SELECT COUNT(last_checkpoint_at) FROM profile_watermarks)",
                    (),
                    |r| Ok((r.get::<i64>(0)?, r.get::<i64>(1)?)),
                )
                .unwrap();
            assert_eq!(ledger, (0, 0));
        }
    }
}
