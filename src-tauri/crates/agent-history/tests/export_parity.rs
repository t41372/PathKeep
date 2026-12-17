//! Frozen exports. Only installation-root spellings (including their
//! path-derived source IDs and tar directory hashes) are normalized. The HTML
//! digests were taken again when that export was redrawn like the reader, and
//! Codex's once more when an output without its call got a name; it writes
//! times, so it is asked for in UTC to be the same on every machine.
#[allow(dead_code)]
#[path = "support/fixtures.rs"]
mod fixtures;
use agent_history::{Archive, SourceRoot};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs,
    io::{Read, Write},
    path::Path,
};

fn write(path: &Path, bytes: &[u8]) {
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, bytes).unwrap();
}

fn hex_digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}
fn canonical(mut value: Value) -> String {
    value.sort_all_objects();
    value.to_string()
}

fn corpus(dir: &Path) -> Vec<SourceRoot> {
    let fixture = fixtures::Fixture::four_harnesses(dir);
    let mut roots = vec![];
    for ((tool, root), path) in fixture.roots.into_iter().zip(fixture.files) {
        let compressed = matches!(path.extension().and_then(|x| x.to_str()), Some("zstd" | "zst"));
        let raw = fs::read(&path).unwrap();
        let plain = if compressed { zstd::decode_all(raw.as_slice()).unwrap() } else { raw };
        let mut data = vec![];
        for line in String::from_utf8(plain)
            .unwrap()
            .replace(&fixture.project, "/synthetic/project")
            .lines()
        {
            writeln!(data, "{}", canonical(serde_json::from_str(line).unwrap())).unwrap();
        }
        if tool == "codex" {
            // Padding yields one giant frame. The long output exercises full_export_parts.
            for _ in 0..4 {
                data.resize(data.len() + (8 << 20), b' ');
                data.push(b'\n');
            }
            writeln!(data,"{}",canonical(json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"demo","output":"synthetic output ".repeat(18000)}}))).unwrap();
        }
        if tool == "deepseek" {
            fs::remove_file(path.with_file_name("session.v3.jsonl")).unwrap();
        }
        fs::write(
            path,
            if compressed { zstd::encode_all(data.as_slice(), 1).unwrap() } else { data },
        )
        .unwrap();
        roots.push(SourceRoot { harness: tool.parse().unwrap(), root });
    }
    roots
}

fn exports(a: &Archive) -> BTreeMap<String, String> {
    let mut result = BTreeMap::new();
    for session in a.list_sessions(&Default::default()).unwrap().items {
        let source = a.source(&session.source_id).unwrap();
        for format in ["markdown", "html", "jsonl", "originals"] {
            let zone = if format == "html" { json!("UTC") } else { Value::Null };
            let q =
                serde_json::from_value(json!({"id":session.id,"format":format,"timeZone":zone}))
                    .unwrap();
            let mut bytes = vec![];
            a.export_conversation(&q, &mut bytes, false, true).unwrap();
            let bytes = match format {
                "jsonl" => String::from_utf8(bytes)
                    .unwrap()
                    .split_inclusive('\n')
                    .map(|l| {
                        canonical(serde_json::from_str(l).unwrap())
                            .replace(&source.id, &format!("source/{}", source.relative_path))
                            + if l.ends_with('\n') { "\n" } else { "" }
                    })
                    .collect::<String>()
                    .into_bytes(),
                "originals" => {
                    let mut original = tar::Builder::new(Vec::new());
                    let mut normalized = tar::Builder::new(Vec::new());
                    for entry in tar::Archive::new(bytes.as_slice()).entries().unwrap() {
                        let mut entry = entry.unwrap();
                        let path = entry.path().unwrap().to_path_buf();
                        let mut data = vec![];
                        entry.read_to_end(&mut data).unwrap();
                        original
                            .append_data(&mut entry.header().clone(), &path, data.as_slice())
                            .unwrap();
                        let name = path
                            .to_str()
                            .unwrap()
                            .replace(&hex_digest(source.root.as_bytes()), "installation");
                        normalized
                            .append_data(&mut entry.header().clone(), name, data.as_slice())
                            .unwrap();
                    }
                    // Includes the GNU long-name records, header checksums, padding and trailer.
                    assert_eq!(hex_digest(&original.into_inner().unwrap()), hex_digest(&bytes));
                    normalized.into_inner().unwrap()
                }
                _ => bytes,
            };
            result.insert(format!("{}/{format}", session.harness), hex_digest(&bytes));
        }
    }
    assert_eq!(result.len(), 16);
    result
}

fn paged_event_digests(a: &Archive) -> BTreeMap<String, String> {
    let mut digests = BTreeMap::new();
    for session in a.list_sessions(&Default::default()).unwrap().items {
        let mut q = agent_history::query::EventQuery::new(session.id);
        q.limit = 2;
        let mut h = Sha256::new();
        loop {
            let page = a.events(&q).unwrap();
            for row in page.items {
                h.update(canonical(serde_json::to_value(row).unwrap()));
                h.update(b"\n");
            }
            q.after = page.next_cursor;
            if q.after.is_none() {
                break;
            }
        }
        digests.insert(session.harness.to_string(), hex::encode(h.finalize()));
    }
    digests
}

#[test]
fn four_formats_reproduce_the_candidate_exports() {
    let dir = tempfile::tempdir().unwrap();
    let roots = corpus(dir.path());
    let a = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    a.backup(&roots, &Default::default()).unwrap();
    let actual = exports(&a);
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/support/export-parity.json");
    let expected: BTreeMap<String, String> =
        serde_json::from_slice(&fs::read(path).unwrap()).unwrap();
    assert_eq!(actual, expected);
    let pages = paged_event_digests(&a);
    let audit = serde_json::to_value(a.verify().unwrap()).unwrap();
    let root = a.root().to_owned();
    drop(a);
    for source in roots {
        fs::remove_dir_all(source.root).unwrap();
    }
    let a = Archive::open(&root, b"").unwrap();
    assert_eq!(exports(&a), expected);
    assert_eq!(paged_event_digests(&a), pages);
    assert_eq!(serde_json::to_value(a.verify().unwrap()).unwrap(), audit);
    let mut cursor = Default::default();
    let mut found = 0;
    loop {
        let rows = a.embedding_rows(&mut cursor).unwrap();
        if rows.is_empty() {
            break;
        }
        for row in rows {
            for (i, c) in row.chunks.iter().enumerate() {
                assert!(!c.text.contains("uniquedeepseekneedle"));
                if c.text.contains("sharedprojectneedle") {
                    let p = a.ai_passage(row.record, i as u32).unwrap().unwrap();
                    assert_eq!(p.text, c.text);
                    let hit = a
                        .semantic_page(
                            &[(row.record, i as u32)],
                            &agent_history::search::ScreenQuery::all("sharedprojectneedle".into()),
                        )
                        .unwrap();
                    assert_eq!(hit[0].1["text"], p.text);
                    found += 1;
                }
            }
        }
    }
    assert_eq!(found, 4);
}
