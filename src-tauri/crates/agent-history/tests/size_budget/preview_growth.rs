//! Calibrate discovery's first-backup estimate on closed, initialized roles.
use super::*;
use serde_json::json;

struct Batch {
    roots: Vec<SourceRoot>,
    conversations: usize,
}

// Both native transports occur in the field. Alternate the generated rollouts
// between them, retaining separate file attachments with their owning session.
fn batches(dir: &Path, corpus: Corpus) -> [Batch; 2] {
    let total =
        corpus.other_conversations + corpus.codex_conversations + corpus.claude_conversations;
    let mut ordinary = vec![corpus.claude, corpus.pi];
    let mut compressed = Vec::new();
    let mut compressed_count = 0;
    for source in [corpus.codex, corpus.deepseek] {
        let dest = dir.join("ordinary").join(source.harness.as_str());
        let mut ordinal = 0;
        let entries: Vec<_> = walkdir::WalkDir::new(&source.root)
            .sort_by_file_name()
            .into_iter()
            .map(Result::unwrap)
            .filter(|e| e.file_type().is_file())
            .collect();
        for entry in entries {
            let file = entry.path();
            let mut target = dest.join(file.strip_prefix(&source.root).unwrap());
            if matches!(file.extension().and_then(|e| e.to_str()), Some("zst" | "zstd")) {
                let bytes = real_shape::decoded(file);
                ordinal += 1;
                if ordinal % 2 == 1
                    && !bytes.windows(b"\"attachmentId\"".len()).any(|w| w == b"\"attachmentId\"")
                {
                    compressed_count += 1;
                    continue;
                }
                target.set_extension("");
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::write(target, bytes).unwrap();
                fs::remove_file(file).unwrap();
            } else {
                fs::create_dir_all(target.parent().unwrap()).unwrap();
                fs::rename(file, target).unwrap();
            }
        }
        ordinary.push(SourceRoot { harness: source.harness, root: dest });
        compressed.push(source);
    }
    [
        Batch { roots: ordinary, conversations: total - compressed_count },
        Batch { roots: compressed, conversations: compressed_count },
    ]
}

#[test]
#[ignore = "release first-backup calibration and independent held-out seed"]
fn measure_preview_growth() {
    let mut training = [[[0u64; 4]; 2]; 2];
    let second = SEED ^ 0x87af;
    let holdout = SEED ^ 0x162c;
    for (run, seed) in [SEED, second, SEED, second, holdout].into_iter().enumerate() {
        let dir = tempfile::tempdir().unwrap();
        let mut corpus = Corpus::write(&dir.path().join("sources"), seed, BUDGET_SIZES);
        corpus.rewind();
        for (transport, batch) in batches(dir.path(), corpus).into_iter().enumerate() {
            let source: u64 = batch.roots.iter().map(|r| tree(&r.root)).sum();
            for mode in 0..2 {
                let root = dir.path().join(format!("archive-{transport}-{mode}"));
                let encrypted = mode == 1;
                create(&root, encrypted);
                let before = sizes(&root);
                let archive = Archive::open(&root, if encrypted { PASSWORD } else { b"" }).unwrap();
                let report = archive.backup(&batch.roots, &Default::default()).unwrap();
                assert_eq!(report.status, "complete", "{:?}", report.issues);
                assert_eq!(
                    archive.chat_counts(&Default::default()).unwrap()["savedRoots"],
                    batch.conversations
                );
                drop(archive);
                let after = sizes(&root);
                let growth = std::array::from_fn::<_, 3, _>(|i| after[i] - before[i]);
                println!(
                    "{}",
                    json!({"seed":seed,"run":run+1,"heldOut":seed==holdout,"encrypted":encrypted,"nativeZstd":transport==1,"source":source,"growth":growth})
                );
                let sums = &mut training[transport][mode];
                if seed != holdout {
                    sums[0] += source;
                    for i in 0..3 {
                        sums[i + 1] += growth[i];
                    }
                } else {
                    let coefficients =
                        std::array::from_fn::<_, 3, _>(|i| (1000 * sums[i + 1]).div_ceil(sums[0]));
                    let predicted = coefficients.map(|k| (source * k).div_ceil(1000));
                    println!(
                        "{}",
                        json!({"encrypted":encrypted,"nativeZstd":transport==1,"coefficients":coefficients,"predicted":predicted,"heldOutActual":growth})
                    );
                }
            }
        }
    }
}
