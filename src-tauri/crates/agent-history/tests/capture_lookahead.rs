//! A tool can rewrite the next transcript while the preceding file publishes.
//! Each displayed version must agree with its evidence, and the next backup
//! must notice a same-length rewrite beyond the first backup’s read boundary.
use agent_history::{
    Archive, Artifact, ArtifactKind, Harness, SourceRoot,
    capture::{BackupOptions, directory_handle, directory_identity, source_identity},
    export::ExportFormat,
    query::SessionQuery,
};
use std::{
    collections::BTreeMap,
    fs,
    io::Read,
    sync::{Arc, OnceLock},
};

#[test]
fn the_grant_bound_read_wins_after_a_same_length_rewrite() {
    let tmp = tempfile::tempdir().unwrap();
    let archive = Archive::create_unencrypted(&tmp.path().join("archive")).unwrap();
    let source = SourceRoot {
        harness: Harness::ClaudeCode,
        root: tmp.path().canonicalize().unwrap().join("claude"),
    };
    let project = source.root.join("projects/project");
    fs::create_dir_all(&project).unwrap();
    let mut files = BTreeMap::new();
    for name in ["first", "second"] {
        let relative = format!("projects/project/{name}.jsonl");
        let path = source.root.join(&relative);
        let line = serde_json::json!({"sessionId":name,"type":"user","uuid":"prompt",
            "message":{"role":"user","content":"before-change"}});
        let bytes = format!("{line}\n");
        fs::write(&path, &bytes).unwrap();
        let artifact = Artifact {
            path: path.clone(),
            relative_path: relative,
            kind: ArtifactKind::Transcript,
            current: true,
            generation: None,
            project_hint: None,
        };
        files.insert(source_identity(&source, &artifact).unwrap(), (path, bytes));
    }
    let rewritten = Arc::new(OnceLock::new());
    let observed = rewritten.clone();
    let settings = BackupOptions {
        approved_directories: Some(BTreeMap::from([(
            source.root.clone(),
            directory_identity(&directory_handle(&source.root).unwrap()).unwrap(),
        )])),
        read_git: false,
        progress: Some(Arc::new(move |p| {
            if p.phase == "raw_committed" && observed.get().is_none() {
                let (id, (path, old)) = files.iter().find(|(id, _)| **id != p.source_id).unwrap();
                let new = old.replace("before-change", "after--change");
                assert_eq!(old.len(), new.len());
                fs::write(path, &new).unwrap();
                observed.set((id.clone(), old.clone(), new)).unwrap();
            }
        })),
        ..Default::default()
    };
    let roots = [source];
    let report = archive.backup(&roots, &settings).unwrap();
    assert_eq!((report.status.as_str(), report.captured), ("complete", 2));
    let (id, before, after) = rewritten.get().unwrap();
    let raw = consistent_revision(&archive, id);
    assert_ne!(raw, *before);
    assert_eq!(&raw, after);
    let again = archive.backup(&roots, &settings).unwrap();
    assert_eq!(again.status, "complete");
    assert_eq!(&consistent_revision(&archive, id), after);
}

fn consistent_revision(archive: &Archive, id: &str) -> String {
    let session = archive
        .list_sessions(&SessionQuery::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| s.source_id == id)
        .unwrap();
    let mut raw = String::new();
    archive.raw_reader(session.revision_id).unwrap().read_to_string(&mut raw).unwrap();
    let row: serde_json::Value = serde_json::from_str(&raw).unwrap();
    let text = row["message"]["content"].as_str().unwrap();
    let header = archive.reader_header(&session.id).unwrap();
    let rows = archive.reader_visible_window(&header, None, 0, 2, &Default::default()).unwrap();
    let parts: Vec<_> = rows.iter().flat_map(|r| r.parts.iter().map(|p| p.text.as_str())).collect();
    assert_eq!(parts, [text]);
    let mut export = Vec::new();
    archive.write_normalized(&session.id, ExportFormat::Jsonl, &mut export).unwrap();
    let export = String::from_utf8(export).unwrap();
    assert!(export.contains(text));
    let other = if text == "before-change" { "after--change" } else { "before-change" };
    assert!(!export.contains(other));
    raw
}
