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
                let captured =
                    capture_raw(archive, &id, source, file, options, report, None, None)?;
                let diagnostics = std::mem::replace(&mut report.issues, previous);
                plan.state.include(&diagnostics);
                if let Some(c) = captured {
                    if !c.unchanged && catalogue::is_catalogue(&file.relative_path) {
                        *archive
                            .antigravity_catalogues
                            .lock()
                            .map_err(|_| Error::Integrity("catalogue lock".into()))? = None;
                    }
                    archive.set_coverage(&id, c.complete)?;
                }
                let key = plan::root_identity(source)?;
                record_diagnostics(
                    archive,
                    source,
                    &key,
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
                &plan::root_identity(source)?,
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
    parser: &mut String,
) -> Result<Option<SessionMetadata>> {
    if source.harness != crate::Harness::Antigravity {
        return Ok(None);
    }
    let Some((id, ext)) = body(path) else { return Ok(None) };
    let job = JobControl { cancel: options.cancel.clone(), ..Default::default() };
    let metadata = catalogue::supplemental(archive, &source.root.to_string_lossy(), id, ext, &job)?;
    let digest = hex::encode(Sha256::digest(serde_json::to_vec(&metadata)?));
    *parser = parser.replacen(":record=", &format!("/{digest}:record="), 1);
    Ok(Some(metadata))
}
