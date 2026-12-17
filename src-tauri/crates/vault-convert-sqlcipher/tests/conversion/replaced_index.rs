//! A converted archive replaced by an old-format snapshot or bundle, while its browsing
//! semantic index is on disk. A restore keeps the index's files; an import replaces `derived`
//! whole, the index with it, as the layout says.
//! Failure modes: the replaced archive's index answers searches of the one that replaced it;
//! the next build reads only what changed since the replaced archive's positions, so pages of
//! the new archive stay out of the index or pages of the old one stay in; a text the two
//! archives share is embedded again instead of keeping its vector.
use super::*;
use vault_core::ai::page_vectors::{Opened, Serving};
use vault_core::{AiProviderConfig, AiProviderPurpose, AiProviderRuntime, Vault};

const PROVIDER: &str = "embed";
const MODEL: &str = "model";
const DIM: usize = 4;
const SHARED: (&str, &str) = ("https://conversion.example/a", "First page");

fn provider() -> AiProviderRuntime {
    AiProviderRuntime {
        config: AiProviderConfig {
            id: PROVIDER.into(),
            default_model: MODEL.into(),
            enabled: true,
            purpose: AiProviderPurpose::Embedding,
            base_url: Some("http://127.0.0.1:1/v1".into()),
            ..Default::default()
        },
        api_key: None,
    }
}

fn config() -> AppConfig {
    let mut config = AppConfig {
        initialized: true,
        git_enabled: false,
        archive_mode: ArchiveMode::Plaintext,
        ..Default::default()
    };
    config.ai.enabled = true;
    config.ai.semantic_index_enabled = true;
    config.ai.embedding_provider_id = Some(PROVIDER.into());
    config.ai.embedding_providers = vec![provider().config];
    config
}

/// An archive of the old format with `pages`, converted, with its index built.
fn converted(pages: &[(&str, &str)]) -> (tempfile::TempDir, Vault) {
    let root = tempfile::tempdir().unwrap();
    let paths = project_paths_with_root(root.path());
    let config = config();
    vault_core::config::ensure_paths(&paths).unwrap();
    vault_core::save_config(&vault_core::ControlGate::acquire(&paths), &config).unwrap();
    vault_convert_sqlcipher::test_support::seed_reader_pages(&paths, &config, None, pages);
    let vault = convert(&paths, &config, None, Default::default(), |_| {}).unwrap().vault;
    let built =
        vault_core::ai::build_seeded_index_for_fixture(&vault, &provider(), DIM, false).unwrap();
    assert_eq!(built.made, pages.len() as u64);
    (root, vault)
}

fn open(vault: &Vault) -> Opened {
    Serving::open(vault, PROVIDER, MODEL, &CancelToken::default()).unwrap()
}

fn serving(vault: &Vault) -> Option<Serving> {
    match open(vault) {
        Opened::Serving(serving) => Some(*serving),
        Opened::OtherArchive => None,
        Opened::Empty => panic!("the index files were removed with the archive"),
    }
}

/// Pages a search can show: a visit that isn't undone, from a profile that exists.
fn visible_pages(vault: &Vault) -> u64 {
    vault
        .store()
        .read(Db::Archive, |s| {
            s.query_one(
                "SELECT COUNT(DISTINCT u.page_id) FROM visits v JOIN urls u ON u.id=v.url_id
                 JOIN source_profiles p ON p.id=v.source_profile_id WHERE v.reverted_at IS NULL",
                (),
                |r| Ok(r.get::<i64>(0)? as u64),
            )
        })
        .unwrap()
}

#[test]
fn an_old_snapshot_or_bundle_gets_an_index_of_its_own_pages() {
    for moving in [false, true] {
        let (_root, live) = converted(&[SHARED]);
        assert_eq!(serving(&live).unwrap().generation.pages, 1);
        let (_old_root, replacement) = if moving {
            let fixtures = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../../tests/fixtures/v0.3-archive");
            let expected: serde_json::Value =
                serde_json::from_slice(&std::fs::read(fixtures.join("expected.json")).unwrap())
                    .unwrap();
            let options = vault_core::ApplyImportOptions {
                confirm_overwrite: true,
                source_archive_key: Some(expected["password"].as_str().unwrap().into()),
            };
            let vault = vault_convert_sqlcipher::bundle::import(
                live.paths(),
                Some(&live),
                None,
                &fixtures.join("bundle.zip"),
                &options,
                Default::default(),
                |_| {},
            )
            .unwrap()
            .1
            .vault;
            (None, vault)
        } else {
            let old_root = tempfile::tempdir().unwrap();
            let paths = project_paths_with_root(old_root.path());
            vault_convert_sqlcipher::test_support::seed_reader_pages(
                &paths,
                live.config(),
                None,
                &[SHARED, ("https://restored.example/page", "Restored")],
            );
            let vault = vault_convert_sqlcipher::restore_snapshot(
                live.paths(),
                Some(&live),
                None,
                &paths.legacy.archive,
                None,
                None,
                Default::default(),
                |_| {},
            )
            .unwrap()
            .vault;
            (Some(old_root), vault)
        };
        if moving {
            assert!(matches!(open(&replacement), Opened::Empty), "an import kept the index");
        } else {
            assert!(serving(&replacement).is_none(), "the replaced archive's index answered");
        }
        let built =
            vault_core::ai::build_seeded_index_for_fixture(&replacement, &provider(), DIM, false)
                .unwrap();
        let index = serving(&replacement).expect("the build published an index of this archive");
        assert_eq!(index.generation.pages, visible_pages(&replacement));
        if moving {
            assert_eq!(built.made, index.generation.vectors, "the bundle shares no text");
        } else {
            assert_eq!(index.generation.pages, 2);
            assert_eq!(built.made, 1, "the shared text was embedded again");
        }
    }
}
