//! Responsibilities: resolve permitted paths and record redacted reference outcomes.
//! Not responsible for: treating native IDs as paths or lowering conversation parse coverage.
use super::{
    RootCapture,
    raw::Raw,
    references,
    retry::{self, Binding, Target},
    source_identity, writer,
};
use crate::{
    Archive, ArtifactKind, Diagnostic, Reference, Result, SourceRoot,
    adapters::{adapter, common},
};

impl RootCapture<'_> {
    pub(super) fn capture_reference(
        &mut self,
        declaring: &SourceRoot,
        parent_revision: i64,
        reference: &Reference,
        (owner, owner_path): (&str, &str),
        damage: Option<(String, Vec<String>)>,
    ) -> Result<bool> {
        if reference.kind == "lineage" && !adapter(declaring.harness).lineage_is_path() {
            return Ok(false);
        }
        if reference.kind == "remote" {
            return outcome(
                self.archive,
                parent_revision,
                reference,
                Some("remote"),
                &mut self.report.issues,
            );
        }
        match references::resolve(declaring, self.declared_roots, reference)? {
            references::Resolution::Inline => {
                outcome(self.archive, parent_revision, reference, None, &mut self.report.issues)
            }
            references::Resolution::Unresolved(diagnostic) => {
                if reference.kind == "lineage" {
                    common::push_diagnostic(&mut self.report.issues, diagnostic);
                    return Ok(false);
                }
                outcome(
                    self.archive,
                    parent_revision,
                    reference,
                    diagnostic.detail.as_deref(),
                    &mut self.report.issues,
                )
            }
            references::Resolution::Local { source, mut artifact } => {
                let identity = source_identity(&source, &artifact)?;
                if reference.kind == "lineage" {
                    artifact.kind = ArtifactKind::Transcript;
                }
                // Preserve the established capture codec for bindings (in particular SQLite).
                // capture_raw grants format recognition only to adapter discovery.
                if self.archive.latest_revision(&identity)?.is_some() {
                    artifact.kind = match self.archive.source(&identity)?.kind.as_str() {
                        "transcript" => ArtifactKind::Transcript,
                        "metadata" => ArtifactKind::Metadata,
                        "sqlite" => ArtifactKind::Sqlite,
                        _ => ArtifactKind::Attachment,
                    };
                }
                if let Some(&target) = self.retries.finished.get(&identity) {
                    return self.finish_reference(declaring, parent_revision, reference, target);
                }
                let waiting = || Binding {
                    owner: owner.into(),
                    owner_path: owner_path.into(),
                    parent: parent_revision,
                    reference: reference.clone(),
                };
                let damage = damage.filter(|(id, _)| id == &identity);
                if let Some(task) = self.retries.waiting.get_mut(&identity) {
                    if let Some((_, chunks)) = damage {
                        task.chunks.extend(chunks);
                        task.chunks.sort_unstable();
                        task.chunks.dedup();
                    }
                    task.bindings.push(waiting());
                    return Ok(false);
                }
                let raw = if let Some((_, chunks)) = damage {
                    self.archive.register_observation(
                        &identity,
                        &source,
                        &artifact,
                        Some(self.report.run_id),
                    )?;
                    super::raw::reject(
                        self.archive,
                        self.report,
                        &identity,
                        &artifact,
                        chunks,
                        false,
                        true,
                    )?
                } else {
                    self.capture_raw(
                        &identity,
                        &source,
                        &artifact,
                        writer::Input::Reference,
                        false,
                    )?
                };
                if let Raw::Repair(chunks) = raw {
                    let task = self.retries.queue(identity, &source, &artifact);
                    task.chunks = chunks;
                    task.bindings.push(waiting());
                    return Ok(false);
                }
                if matches!(raw, Raw::Changing) {
                    self.retries.queue(identity, &source, &artifact).bindings.push(waiting());
                    return Ok(false);
                }
                if let Raw::Saved(file) = &raw
                    && artifact.kind != ArtifactKind::Transcript
                {
                    self.archive.set_coverage(&identity, file.complete)?;
                }
                self.finish_reference(declaring, parent_revision, reference, Target::from(&raw))
            }
        }
    }

    pub(super) fn finish_reference(
        &mut self,
        declaring: &SourceRoot,
        parent: i64,
        reference: &Reference,
        target: Target,
    ) -> Result<bool> {
        let archive = self.archive;
        let report = &mut *self.report;
        let lineage = reference.kind == "lineage";
        match target {
            Target::Saved(revision) => {
                if declaring.harness == crate::Harness::Deepseek
                    && reference.kind == "attachment"
                    && let Some(digest) = deepseek_object_digest(&reference.target)
                    && archive.revision(revision)?.digest != digest
                {
                    return outcome(
                        archive,
                        parent,
                        reference,
                        Some("damaged"),
                        &mut report.issues,
                    );
                }
                archive.bind_reference(parent, reference, revision)?;
                if lineage {
                    Ok(false)
                } else {
                    outcome(archive, parent, reference, None, &mut report.issues)
                }
            }
            Target::Changing => {
                let kept =
                    archive.bound_reference(parent, reference)?.is_some_and(|r| r.bytes_retained);
                let key = format!("{parent}/{}", crate::archive::reference_key(reference)?);
                retry::defer(
                    archive,
                    report,
                    declaring,
                    &super::root_identity(declaring)?,
                    &key,
                    if lineage { "lineage" } else { "attachment" },
                    None,
                    kept,
                )?;
                if lineage {
                    Ok(false)
                } else {
                    let reason = (!kept).then_some("changing");
                    archive.record_reference_outcome(parent, reference, reason, reason)
                }
            }
            Target::Unavailable("damaged")
                if lineage
                    || archive
                        .bound_reference(parent, reference)?
                        .is_some_and(|r| r.bytes_retained) =>
            {
                // The old binding remains available, but this capture still failed.
                common::push_diagnostic(&mut report.issues, super::raw::damaged_warning(None));
                if lineage {
                    Ok(false)
                } else {
                    archive.record_reference_outcome(parent, reference, Some("damaged"), None)
                }
            }
            Target::Unavailable(reason) if !lineage => {
                outcome(archive, parent, reference, Some(reason), &mut report.issues)
            }
            Target::Unavailable(_) => {
                super::issue(&mut report.issues, "lineage_authority_unavailable", None);
                Ok(false)
            }
        }
    }
}

fn deepseek_object_digest(target: &str) -> Option<&str> {
    let object = target
        .strip_prefix("attachments/v1/objects/")
        .or_else(|| target.strip_prefix("attachments/v1/file-objects/"))?;
    let (prefix, digest) = object.split_once('/')?;
    (digest.len() == 64 && digest.get(..2) == Some(prefix)).then_some(digest)
}

pub(super) fn attachment_issue(issues: &mut Vec<Diagnostic>, reason: &str) {
    let issue = Diagnostic {
        code: "attachment_not_retained".into(),
        path: None,
        ordinal: None,
        detail: Some(reason.into()),
        omitted_warnings: Vec::new(),
    };
    // This condition belongs to the referring file even if earlier references
    // exhausted its diagnostic samples. Run-level CLI samples stay bounded.
    if reason == "missing" {
        if !issues.iter().any(Diagnostic::missing_attachment) {
            issues.push(issue);
        }
    } else {
        common::push_diagnostic(issues, issue);
    }
}

fn outcome(
    archive: &Archive,
    revision: i64,
    reference: &Reference,
    reason: Option<&str>,
    issues: &mut Vec<Diagnostic>,
) -> Result<bool> {
    // A file can disappear locally after it was successfully retained. Its
    // existing binding still supplies the file; that is not an unkept attachment.
    let retained = if reason.is_some() {
        archive.bound_reference(revision, reference)?.is_some_and(|info| info.bytes_retained)
    } else {
        false
    };
    let unavailable = reason.filter(|_| !retained);
    if let Some(reason) = unavailable {
        attachment_issue(issues, reason);
    }
    let observed = if reason == Some("damaged") { reason } else { unavailable };
    archive.record_reference_outcome(revision, reference, observed, unavailable)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Harness, capture::BackupOptions};
    use serde_json::json;
    use sha2::{Digest, Sha256};
    use std::fs;

    #[test]
    fn deepseek_object_names_cannot_bind_different_bytes() {
        for (kind, dir) in [("image", "objects"), ("file", "file-objects")] {
            let tmp = tempfile::tempdir().unwrap();
            let root = tmp.path().join("dsh");
            let source = SourceRoot { harness: Harness::Deepseek, root: root.clone() };
            let digest = hex::encode(Sha256::digest(b"first"));
            let relative = format!("attachments/v1/{dir}/{}/{digest}", &digest[..2]);
            let path = root.join(&relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            let chat = root.join("sessions/project/chat/session.v4.jsonl");
            fs::create_dir_all(chat.parent().unwrap()).unwrap();
            let head =
                json!({"type":"session","id":"chat","version":4,"createdAt":1,"cwd":"/project"});
            let msg = json!({"type":"user/message","seq":0,"time":2,"surfaceOp":"append","data":{"id":"u","role":"user","source":{"kind":"user"},
                "content":[{"type":kind,"attachment":{"attachmentId":format!("sha256:{digest}"),"bytes":5,"name":"sample","mediaType":"image/png"}}]}});
            fs::write(&chat, format!("{head}\n{msg}\n")).unwrap();
            for had_good in [true, false] {
                let archive =
                    Archive::create_unencrypted(&tmp.path().join(format!("archive-{had_good}")))
                        .unwrap();
                let backup = || {
                    archive
                        .backup(std::slice::from_ref(&source), &BackupOptions::default())
                        .unwrap()
                };
                if had_good {
                    fs::write(&path, b"first").unwrap();
                    backup();
                }
                fs::write(&path, b"wrong").unwrap();
                let report = backup();
                let item = archive.list_sessions(&Default::default()).unwrap().items.remove(0);
                let reference = Reference {
                    kind: "attachment".into(),
                    target: relative.clone(),
                    end_byte_offset: None,
                    end_ordinal_exclusive: None,
                };
                let header = archive.chat_header(&item.id).unwrap();
                let bytes=archive.chat_attachment(&serde_json::from_value(json!({
                    "id":item.id,"publication":header["publication"],"sourceId":item.source_id,"ordinal":1,
                    "key":crate::archive::reference_key(&reference).unwrap(),"offset":0,"limit":16})).unwrap(),&Default::default());
                if had_good {
                    assert_eq!(bytes.unwrap()["bytes"], json!(b"first".as_slice()));
                } else {
                    assert!(bytes.is_err());
                    assert_eq!(report.status, "partial");
                    assert_eq!(item.attachments_not_kept, 1);
                }
                assert_eq!(
                    archive.reference_reason(item.revision_id, &reference).unwrap(),
                    Some(Some("damaged".into()))
                );
                let wrong = hex::encode(Sha256::digest(b"wrong"));
                let rev = archive
                    .store
                    .read(vault_store::Db::AgentHistoryEvidence, move |s| {
                        s.query_one(
                            "SELECT id FROM ah_revisions WHERE digest=?1 AND state='complete'",
                            [wrong],
                            |r| Ok(r.get::<i64>(0)?),
                        )
                    })
                    .unwrap();
                let mut evidence = Vec::new();
                archive.write_raw(rev, &mut evidence).unwrap();
                assert_eq!(evidence, b"wrong");
            }
        }
    }
}
