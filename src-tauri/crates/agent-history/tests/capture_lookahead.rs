//! A tool can rewrite the next transcript while the preceding file publishes.
//! The second raw revision and its conversation must both reflect the ordered,
//! grant-bound read, including when old and new lengths match.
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
fn a_rewrite_between_files_replaces_both_the_raw_bytes_and_the_parse() {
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
                fs::write(path, &new).unwrap();
                observed.set((id.clone(), new)).unwrap();
            }
        })),
        ..Default::default()
    };
    let report = archive.backup(&[source], &settings).unwrap();
    assert_eq!((report.status.as_str(), report.captured), ("complete", 2));
    let (id, expected) = rewritten.get().unwrap();
    let session = archive
        .list_sessions(&SessionQuery::default())
        .unwrap()
        .items
        .into_iter()
        .find(|s| &s.source_id == id)
        .unwrap();
    let mut raw = String::new();
    archive.raw_reader(session.revision_id).unwrap().read_to_string(&mut raw).unwrap();
    assert_eq!(&raw, expected);
    let mut export = Vec::new();
    archive.write_normalized(&session.id, ExportFormat::Jsonl, &mut export).unwrap();
    let export = String::from_utf8(export).unwrap();
    assert!(export.contains("after--change"));
    assert!(!export.contains("before-change"));
}
