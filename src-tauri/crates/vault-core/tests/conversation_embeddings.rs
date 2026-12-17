//! Release-scale indexing and retrieval through the installed in-app model.
use agent_history::Archive;
use vault_core::{
    AiProviderConfig, AiProviderRuntime,
    ai::{conversation_vectors, select_embedding_provider},
};
#[test]
#[ignore = "requires the verified production model files"]
fn build_conversation_embeddings() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("archive");
    let roots = std::env::var("AH_SEARCH_ROOTS").map_or(120000, |n| n.parse().unwrap());
    std::fs::create_dir_all(&root).unwrap();
    let mut paths = vault_core::project_paths_with_root(&root);
    paths.models_dir = std::path::PathBuf::from(std::env::var_os("AH_MODELS_DIR").unwrap());
    let r = AiProviderRuntime {
        config: AiProviderConfig {
            id: "in-app".into(),
            base_url: Some(vault_core::ai::STATIC_INAPP_BASE_URL.into()),
            default_model: vault_core::ai::DEFAULT_STATIC_MODEL_REPO.into(),
            ..Default::default()
        },
        api_key: None,
    };
    use vault_core::{AiCapability, AppConfig, ControlGate, KindState, Vault};
    let mut cfg = AppConfig { initialized: true, ..Default::default() };
    cfg.ai.enabled = true;
    cfg.ai.semantic_index_enabled = true;
    cfg.ai.embedding_provider_id = Some(r.config.id.clone());
    cfg.ai.embedding_providers = vec![r.config.clone()];
    cfg.agent_viewer.build_semantic_index = true;
    cfg.capture_policy.agent_history = KindState::On;
    std::fs::write(&paths.config_path, serde_json::to_vec(&cfg).unwrap()).unwrap();
    vault_core::save_config(&ControlGate::acquire(&paths), &cfg).unwrap();
    let vault = Vault::open(paths.clone(), cfg, None).unwrap();
    let a = vault.agent_history().unwrap();
    let distinct_prompts = std::env::var("AH_DISTINCT_PROMPTS").as_deref() == Ok("1");
    let source = temp.path().join("pi");
    std::fs::create_dir_all(source.join("sessions")).unwrap();
    for n in 0..roots {
        use std::io::Write;
        let mut out = std::io::BufWriter::new(
            std::fs::File::create(source.join(format!("sessions/{n}.jsonl"))).unwrap(),
        );
        writeln!(out, "{}", serde_json::json!({"type":"session","id":format!("s{n}"),"version":3}))
            .unwrap();
        for rank in 0..120 {
            let (role, body) = match rank % 4 {
                _ if n == 0 && rank == 119 => {
                    ("assistant", "the singularneedle at the oldest tail".into())
                }
                0 => (
                    "user",
                    if distinct_prompts {
                        format!("please inspect task {rank} in project {n}")
                    } else {
                        "please inspect the commonword in this saved conversation".into()
                    },
                ),
                2 => ("toolResult", "synthetic tool output".into()),
                _ => ("assistant", "synthetic response with a reproducible transcript body".into()),
            };
            writeln!(out,"{}",serde_json::json!({"type":"message","id":rank.to_string(),"parentId":(rank>0).then(||(rank-1).to_string()),"message":{"role":role,"content":[{"type":"text","text":body}]}})).unwrap();
        }
    }
    a.backup(
        &[agent_history::SourceRoot { harness: agent_history::Harness::Pi, root: source }],
        &Default::default(),
    )
    .unwrap();
    let permit =
        || vault_core::ai::conversations::consent(&vault, AiCapability::SemanticIndex).map(drop);
    eprintln!("Corpus ready; measuring model load and publication");
    let started = std::time::Instant::now();
    let engine = select_embedding_provider(&paths, &r).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let cancel = Default::default();
    let g = rt
        .block_on(conversation_vectors::build(&a, &r, &engine, &cancel, permit, |_, _| {}, |_| {}))
        .unwrap()
        .generation;
    let elapsed = started.elapsed().as_millis();
    assert_eq!(g.passages, roots as u64 * 90);
    assert_eq!(g.vectors, if distinct_prompts { roots as u64 * 30 + 2 } else { 3 });
    let bytes: u64 = walkdir::WalkDir::new(
        vault_layout::path(&root, vault_layout::ArtifactId::AgentHistorySearch).join("semantic"),
    )
    .into_iter()
    .map(|e| e.unwrap())
    .filter(|e| e.file_type().is_file())
    .map(|e| e.metadata().unwrap().len())
    .sum();
    println!(
        "{}",
        serde_json::json!({"distinctPrompts":distinct_prompts,"roots":roots,"passages":g.passages,"uniqueVectors":g.vectors,"elapsedMs":elapsed,"bytes":bytes,"model":r.config.default_model})
    );
}

#[test]
#[ignore = "requires the verified production model files"]
fn model2vec_ranks_a_paraphrase_above_an_unrelated_conversation() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("archive");
    let archive = Archive::create_unencrypted(&root).unwrap();
    let pi = temp.path().join("pi");
    std::fs::create_dir_all(pi.join("sessions")).unwrap();
    for (id, text) in [
        ("pet", "The veterinarian treated a sick puppy at the animal hospital."),
        ("query", "A database index accelerates SQL joins and query planning."),
    ] {
        let header = serde_json::json!({"type":"session","version":3,"id":id,"cwd":"/project","timestamp":"2026-11-10T12:00:00Z"});
        let message = serde_json::json!({"type":"message","id":"u","parentId":null,"message":{"role":"user","content":text}});
        std::fs::write(pi.join(format!("sessions/{id}.jsonl")), format!("{header}\n{message}\n"))
            .unwrap();
    }
    archive
        .backup(
            &[agent_history::SourceRoot { harness: agent_history::Harness::Pi, root: pi }],
            &Default::default(),
        )
        .unwrap();
    let mut paths = vault_core::project_paths_with_root(&root);
    paths.models_dir = std::env::var_os("AH_MODELS_DIR").unwrap().into();
    let runtime = AiProviderRuntime {
        config: AiProviderConfig {
            id: "in-app".into(),
            base_url: Some(vault_core::ai::STATIC_INAPP_BASE_URL.into()),
            default_model: vault_core::ai::DEFAULT_STATIC_MODEL_REPO.into(),
            ..Default::default()
        },
        api_key: None,
    };
    let engine = select_embedding_provider(&paths, &runtime).unwrap();
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let cancel = Default::default();
    rt.block_on(conversation_vectors::build(
        &archive,
        &runtime,
        &engine,
        &cancel,
        || Ok(()),
        |_, _| {},
        |_| {},
    ))
    .unwrap();
    let ranked = rt
        .block_on(conversation_vectors::rank(
            &archive,
            &runtime,
            &engine,
            "medical care for an ill dog",
            &cancel,
            || Ok(()),
        ))
        .unwrap();
    assert_eq!((ranked.generation.passages, ranked.generation.vectors), (2, 2));
    use vault_core::ai::{EmbeddingProvider, EmbeddingRole};
    let q = rt
        .block_on(engine.embed(&["medical care for an ill dog".into()], EmbeddingRole::Query))
        .unwrap();
    let other = rt
        .block_on(engine.embed(
            &["A database index accelerates SQL joins and query planning.".into()],
            EmbeddingRole::Document,
        ))
        .unwrap();
    let unrelated_score: f32 = q[0].iter().zip(&other[0]).map(|(x, y)| x * y).sum();
    let hits = ranked.hits;
    assert_eq!(hits.len(), 2);
    assert!(hits[0].score > unrelated_score);
    let first = archive.ai_passage(hits[0].record, hits[0].chunk).unwrap().unwrap();
    assert!(first.text.contains("veterinarian"), "{first:?}");
    assert!(hits.iter().skip(1).all(|h| h.score < hits[0].score));
    println!(
        "{}",
        serde_json::json!({"query":"medical care for an ill dog","petScore":hits[0].score,"unrelatedFloatScore":unrelated_score,"otherReturnedScore":hits.get(1).map(|h|h.score)})
    );
}

/// The model-independent address contract also runs without installed model files.
#[test]
fn sparse_embedding_pages_resume_and_resolve_a_later_chunk() {
    use agent_history::{
        Harness, SourceRoot,
        search::{ScreenQuery, SearchQuery},
    };
    use std::io::Write;
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().join("pi");
    std::fs::create_dir_all(root.join("sessions")).unwrap();
    let mut file =
        std::io::BufWriter::new(std::fs::File::create(root.join("sessions/rows.jsonl")).unwrap());
    writeln!(file, "{}", serde_json::json!({"type":"session","id":"pages","version":3})).unwrap();
    for i in 0..514 {
        let parts = if i == 513 {
            serde_json::json!([{"type":"thinking","thinking":"a thought"},{"type":"text","text":format!("{} secondchunkword","界".repeat(1024))}])
        } else {
            serde_json::json!([{"type":"text","text":format!("ordinary reply {i}")}])
        };
        writeln!(file,"{}",serde_json::json!({"type":"message","id":i.to_string(),"parentId":(i>0).then(||(i-1).to_string()),"message":{"role":"assistant","content":parts}})).unwrap();
    }
    drop(file);
    let archive = Archive::create_unencrypted(&dir.path().join("archive")).unwrap();
    archive.backup(&[SourceRoot { harness: Harness::Pi, root }], &Default::default()).unwrap();
    let mut cursor = Default::default();
    let first = archive.embedding_rows(&mut cursor).unwrap();
    let last = archive.embedding_rows(&mut cursor).unwrap();
    assert_eq!((first.len(), last.len()), (512, 2));
    assert!(archive.embedding_rows(&mut cursor).unwrap().is_empty());
    let record = last.last().unwrap();
    let hits = archive
        .search_page(
            &SearchQuery {
                text: "secondchunkword".into(),
                harness: None,
                project_path: None,
                limit: 1,
            },
            0,
        )
        .unwrap();
    assert_eq!(hits.items[0].chunk, 2);
    let passage = archive.ai_passage(record.record, 2).unwrap().unwrap();
    assert_eq!(passage.text, " secondchunkword");
    let page =
        archive.semantic_page(&[(record.record, 2)], &ScreenQuery::all("meaning".into())).unwrap();
    assert_eq!(page[0].1["text"], passage.text);
    assert_eq!(page[0].1["start"], 1024);
    assert_eq!(page[0].1["part"], 1);
}
