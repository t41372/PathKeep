//! Responsibilities: capture catalogues before bodies and attach diagnostics to the affected source.
//! Not responsible for: decoding native messages or changing raw evidence.

use super::*;
use crate::adapters::antigravity::{body, catalogue};
use crate::{SessionMetadata, read_model::JobControl};
use sha2::{Digest, Sha256};

pub(super) fn capture_metadata(
    archive: &Archive,
    sources: &[SourceRoot],
    planned: &mut [publication::Inventory],
    options: &BackupOptions,
    report: &mut BackupReport,
) -> Result<()> {
    if !sources.iter().any(|s| s.harness == crate::Harness::Antigravity) {
        return Ok(());
    }
    for (source, plan) in sources.iter().zip(planned.iter_mut()) {
        if source.harness != crate::Harness::Antigravity {
            continue;
        }
        let Some(discovery) = &plan.discovery else { continue };
        let root_key = &plan.root_id;
        let files = std::mem::take(&mut plan.files);
        for planned_file in files {
            let file = &planned_file.artifact;
            if catalogue::is_catalogue(&file.relative_path)
                || file.relative_path.starts_with("annotations/")
            {
                if !discovery.still_selected() {
                    issue(&mut plan.issues, "root_changed", source.root.to_str());
                    break;
                }
                check_cancel(options)?;
                notify_phase(options, "file_found", Some(source.harness));
                let id = source_identity(source, file)?;
                let previous = std::mem::take(&mut report.issues);
                // The catalogue is read before any body, so a file still being written
                // gets its second attempt here; a second change leaves it for next time.
                let input = || writer::Input::Discovered(None);
                let mut captured =
                    capture_raw(archive, &id, source, file, options, report, input(), false)?;
                if matches!(captured, raw::Raw::Changing) {
                    captured =
                        capture_raw(archive, &id, source, file, options, report, input(), true)?;
                }
                if let raw::Raw::Repair(chunks) = captured {
                    captured = capture_raw(
                        archive,
                        &id,
                        source,
                        file,
                        options,
                        report,
                        writer::Input::Repair { chunks, reference: false },
                        true,
                    )?;
                }
                let diagnostics = std::mem::replace(&mut report.issues, previous);
                plan.state.include(&diagnostics);
                match captured {
                    raw::Raw::Changing => {
                        plan.state.changing = true;
                        retry::defer_file(archive, report, source, root_key, &id, file)?;
                    }
                    raw::Raw::Repair(_) => unreachable!("readback retries are bounded"),
                    raw::Raw::Unavailable(_) => {}
                    raw::Raw::Saved(c) => {
                        if !c.unchanged && catalogue::is_catalogue(&file.relative_path) {
                            *archive
                                .antigravity_catalogues
                                .lock()
                                .map_err(|_| Error::Integrity("catalogue lock".into()))? = None;
                        }
                        archive.set_coverage(&id, c.complete)?;
                    }
                }
                record_diagnostics(
                    archive,
                    source,
                    root_key,
                    Some(&file.relative_path),
                    report,
                    diagnostics,
                )?;
            } else {
                plan.files.push(planned_file);
            }
        }
    }

    let job = JobControl { cancel: options.cancel.clone(), ..Default::default() };
    for (root, path) in catalogue::damaged(archive, &job)? {
        if let Some((source, plan)) = sources.iter().zip(planned.iter_mut()).find(|(s, _)| {
            s.harness == crate::Harness::Antigravity && s.root == std::path::Path::new(&root)
        }) {
            let diagnostic =
                crate::adapters::antigravity::issue(&path, "invalid_conversation_catalogue");
            plan.state.include(std::slice::from_ref(&diagnostic));
            record_diagnostics(
                archive,
                source,
                &plan.root_id,
                Some(&path),
                report,
                vec![diagnostic],
            )?;
        }
    }
    Ok(())
}

/// Include independently captured metadata in the parser cache key, including title-only edits.
pub(super) fn supplement(
    archive: &Archive,
    source: &SourceRoot,
    path: &str,
    options: &BackupOptions,
) -> Result<Option<(SessionMetadata, String)>> {
    if source.harness != crate::Harness::Antigravity {
        return Ok(None);
    }
    let Some((id, ext)) = body(path) else { return Ok(None) };
    let job = JobControl { cancel: options.cancel.clone(), ..Default::default() };
    let metadata = catalogue::supplemental(archive, &source.root.to_string_lossy(), id, ext, &job)?;
    let digest = hex::encode(Sha256::digest(serde_json::to_vec(&metadata)?));
    Ok(Some((metadata, digest)))
}
