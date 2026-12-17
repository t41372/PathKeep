//! Authenticate the planned grants and prior heads before moving any prepared payload.
//! A file that fails its grant or archive checks stays in its ordered consumer slot.
use super::*;
use crate::archive::{NativeBytes, NativeEvidence, SliceCodec};
use crate::capture::{check_cancel, files, preparation::Work, publication_timer::Publisher};

pub(super) fn admit(
    destination: Destination<'_>,
    options: &BackupOptions,
    publisher: &Publisher<'_>,
    files: &[PlannedFile],
    window: &mut Window,
    closes_listing: bool,
) -> Result<Vec<pipeline::Group>> {
    let Destination { archive, root, .. } = destination;
    let mut checks = Vec::with_capacity(files.len());
    let mut target_ids = std::collections::HashSet::new();
    for id in files.iter().filter_map(|f| f.id.as_ref()) {
        if !target_ids.insert(id.clone()) {
            // Leave duplicate primary identities in their ordered slots.
            return Ok(Vec::new());
        }
    }
    let mut sources = Vec::with_capacity(files.len());
    let mut names = Vec::with_capacity(files.len());
    for (index, (file, slot)) in files.iter().zip(&window.queue).enumerate() {
        let admission = inspect(
            destination,
            options,
            index,
            file,
            slot.as_ref(),
            &mut checks,
            &mut target_ids,
        )?;
        let (source, related) = admission.unzip();
        sources.push(source);
        names.push(related);
    }
    let (prior, rejected) = prior::inspect(archive, checks)?;
    for index in rejected {
        sources[index] = None;
        names[index] = None;
    }
    let ready = publisher.ready_in(root.harness, files, &names, &window.groups);
    let mut groups = Vec::new();
    for range in &window.groups {
        let mut group = pipeline::Group::new();
        for index in range.clone() {
            let Some(source) = sources[index].take() else { continue };
            let file = &files[index];
            let slot = &mut window.queue[index];
            let (previous, bytes, facts, prefix, launch, mut scan) = match slot.take() {
                Some(Prepared::Native(native)) => {
                    let chunks = native
                        .payloads
                        .expect("native batch input")
                        .into_chunks(&source.id, SliceCodec::for_path(&source.relative_path));
                    let previous = match file.work {
                        Work::Native(old) => old.map(|p| p.0),
                        _ => None,
                    };
                    let bytes = NativeBytes {
                        digest: native.snapshot.digest,
                        length: native.snapshot.byte_len,
                        chunks,
                    };
                    (
                        previous,
                        Some(bytes),
                        native.snapshot.facts,
                        native.prefix,
                        native.launch_call,
                        native.parsed,
                    )
                }
                Some(Prepared::Retained { revision, parsed, .. }) => {
                    (Some(revision), None, None, None, None, parsed)
                }
                _ => unreachable!("eligible batch input"),
            };
            let report = scan.as_mut().and_then(|s| {
                let report = s.encoded.take();
                s.report_saved = report.is_some();
                report
            });
            let references = scan
                .as_mut()
                .and_then(|s| s.references.take())
                .unwrap_or_default()
                .into_iter()
                .map(|r| {
                    Ok(crate::archive::BatchReference {
                        key: r.key,
                        reason: r.reason,
                        target: r
                            .local
                            .map(|target| {
                                let stored = prior.get(&target.source);
                                let mut file = target.into_file()?;
                                if let Some(stored) = stored {
                                    file.previous = Some(stored.revision);
                                    if stored.same_bytes {
                                        file.bytes = None;
                                    }
                                }
                                Ok::<_, Error>(file)
                            })
                            .transpose()?,
                    })
                })
                .collect::<Result<Vec<_>>>()?;
            group.push(
                window.first + index,
                BatchFile {
                    new_reservation: false,
                    prepare_head: !(closes_listing && index + 1 == files.len())
                        && ready[index]
                        && scan
                            .as_ref()
                            .is_some_and(|s| s.summary.is_some() || !references.is_empty()),
                    references,
                    source,
                    launch,
                    previous,
                    bytes,
                    evidence: NativeEvidence { prefix, report, facts },
                },
                scan,
            );
        }
        if group.len() > 0 {
            groups.push(group);
        }
    }
    check_cancel(options)?;
    Ok(groups)
}

fn inspect(
    destination: Destination<'_>,
    options: &BackupOptions,
    index: usize,
    file: &PlannedFile,
    prepared: Option<&Prepared>,
    checks: &mut Vec<prior::Check>,
    target_ids: &mut std::collections::HashSet<String>,
) -> Result<Option<(crate::archive::SourceInfo, Vec<String>)>> {
    let Destination { root, archive, .. } = destination;
    let id = file.id.as_deref().expect("planned source");
    let (previous, digest, scan, reserved) = match prepared {
        Some(Prepared::Native(native)) => {
            #[cfg(test)]
            if let Some(observe) = &options.after_inspection {
                observe(&file.artifact.path);
            }
            if archive
                .source_files
                .confirm_prepared(
                    &file.artifact.path,
                    &root.root,
                    &native.snapshot,
                    options.directory(&root.root)?,
                    &|| options.cancel.check().is_err(),
                )
                .is_err()
            {
                check_cancel(options)?;
                return Ok(None);
            }
            let previous = match file.work {
                Work::Native(old) => old.map(|p| p.0),
                _ => None,
            };
            (
                previous,
                Some(native.snapshot.digest.as_str()),
                native.parsed.as_deref(),
                matches!(native.payloads, Some(PreparedSlices::Staged(_))),
            )
        }
        Some(Prepared::Retained { revision, parsed, .. }) => {
            let directory = options.directory(&root.root)?;
            if !file.prior_facts.as_ref().is_some_and(|f| {
                files::matches_facts(&file.artifact.path, &root.root, directory, f)
            }) {
                return Ok(None);
            }
            (Some(*revision), None, parsed.as_deref(), false)
        }
        _ => unreachable!("eligible batch input"),
    };
    for local in scan
        .into_iter()
        .flat_map(|s| s.references.iter().flatten())
        .filter_map(|r| r.local.as_ref())
    {
        if !target_ids.insert(local.source.clone())
            || archive
                .source_files
                .confirm_prepared(
                    &local.file.path,
                    &local.root.root,
                    &local.snapshot,
                    options.directory(&local.root.root)?,
                    &|| options.cancel.check().is_err(),
                )
                .is_err()
        {
            check_cancel(options)?;
            return Ok(None);
        }
        checks.push(prior::Check {
            index,
            source: local.source.clone(),
            previous: None,
            digest: Some(local.snapshot.digest.clone()),
            reference: true,
            kind: "attachment".into(),
            conversation: None,
            reserved: matches!(local.slices, PreparedSlices::Staged(_)),
        });
    }
    let conversation = match &file.work {
        Work::Refresh { conversation, .. } => Some(conversation.clone()),
        _ => scan.and_then(|s| s.key.as_ref()).map(|key| key.id(root.harness, id)),
    };
    let source = crate::archive::descriptor(id, root, &file.artifact)?;
    let mut related = Vec::new();
    if let Some(scan) = scan
        && let Some(key) = &scan.key
    {
        related.push(key.native_id.clone());
        related.extend(key.relation.base_native_id.clone());
        related.extend(key.relation.forked_from_native_id.clone());
        related.extend(key.relation.parent_native_id.clone());
        related.extend(scan.report.session.as_ref().and_then(|s| s.parent_session_id.clone()));
        related.extend(
            crate::adapters::adapter(root.harness).physical_source_id(&file.artifact.relative_path),
        );
    }
    checks.push(prior::Check {
        index,
        source: id.to_owned(),
        reference: false,
        previous,
        digest: digest.map(str::to_owned),
        kind: source.kind.clone(),
        conversation,
        reserved,
    });
    Ok(Some((source, related)))
}
