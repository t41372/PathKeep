//! Exercise the host selector, page ranking and result counts with the offline transport.
//! Does not start the desktop worker or contact a site.
use super::*;
use crate::{
    Vault, content_fetch_schedule_eta_secs, content_fetch_settings, drain_one_content_fetch_job,
    enqueue_content_fetch_working_set,
};
use std::time::Duration;

fn offer(v: &Vault, url: &str) -> i64 {
    seed_page(v, url);
    enqueue_native(&TestDatabase::new(v, Db::Intelligence), &payload(url, 1)).unwrap()
}

fn number(v: &Vault, sql: &'static str) -> i64 {
    v.read(Db::Intelligence, move |s| Ok(s.query_one(sql, (), |r| Ok(r.get(0)?))?)).unwrap()
}

#[test]
fn blocked_hosts_cost_no_claim_and_do_not_hold_up_ready_pages() {
    let v = Vault::open_temp_with_key(Some([12; 32])).unwrap().with_config(consenting_config());
    let slow = unique_host("slow");
    let fast = unique_host("fast");
    hold_host(&slow, Duration::from_secs(1800));
    hold_host(&fast, Duration::from_secs(120));
    for i in 0..12 {
        offer(&v, &format!("https://{slow}/{i}"));
    }
    offer(&v, &format!("https://{fast}/1"));
    let ready = offer(&v, "https://other.example/1");
    assert!(drain_one_content_fetch_job(&v).unwrap(), "ready site should finish immediately");
    assert_eq!(number(&v, "SELECT id FROM intelligence_jobs WHERE state='succeeded'"), ready);
    assert!(!drain_one_content_fetch_job(&v).unwrap());
    assert!(matches!(content_fetch_schedule_eta_secs(&v).unwrap(), Some(115..=120)));
    assert_eq!(number(&v, "SELECT SUM(attempt) FROM intelligence_jobs WHERE state='queued'"), 0);
}

#[test]
fn exhausted_budget_leaves_the_entire_waiting_batch_untouched() {
    let v = Vault::open_temp().unwrap().with_config(consenting_config());
    let host = unique_host("full");
    for i in 0..15 {
        offer(&v, &format!("https://{host}/{i}"));
    }
    for _ in 0..8 {
        assert!(drain_one_content_fetch_job(&v).unwrap());
    }
    let changes = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let count = changes.clone();
    v.store().on_table_writes(&[(Db::Intelligence, &["INTELLIGENCE_JOBS"])], move |_| {
        count.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    });
    for _ in 0..3 {
        assert!(!drain_one_content_fetch_job(&v).unwrap());
    }
    assert_eq!(changes.load(std::sync::atomic::Ordering::Relaxed), 0);
    assert!(matches!(content_fetch_schedule_eta_secs(&v).unwrap(), Some(25..=30)));
}

#[test]
fn repo_waits_for_api_host_only() {
    let v = Vault::open_temp().unwrap().with_config(consenting_config());
    hold_host("api.github.com", Duration::from_secs(240));
    offer(&v, "https://github.com/owner/repo");
    offer(&v, "https://github.com/owner/repo/issues/1");
    assert!(drain_one_content_fetch_job(&v).unwrap());
    assert_eq!(
        number(
            &v,
            "SELECT COUNT(*) FROM page_content_enrichments WHERE content_source='generic-readable'"
        ),
        1
    );
    assert!(matches!(content_fetch_schedule_eta_secs(&v).unwrap(), Some(235..=240)));
}

#[test]
fn count_text_separately_from_negative_results() {
    let v = Vault::open_temp().unwrap().with_config(consenting_config());
    offer(&v, "https://text.example/article");
    offer(&v, "http://blocked.example/article");
    for _ in 0..2 {
        assert!(drain_one_content_fetch_job(&v).unwrap());
    }
    let id = offer(&v, "https://absent.example/article");
    execute_content_fetch_job_with_fetcher(&v, id, &FakeFetcher::new()).unwrap();
    let status = serde_json::to_value(content_fetch_settings(&v).unwrap()).unwrap();
    assert_eq!(status["summarizedPages"], 1);
    assert_eq!(status["unavailablePages"], 2);
    assert!(status.get("storedRecords").is_none());
}

fn ranked_archive() -> Vault {
    let v = Vault::open_temp().unwrap().with_config(consenting_config());
    v.write(Db::Archive, Priority::Batch, |s| {
        s.execute(
            "INSERT INTO source_profiles
                (id,browser_kind,profile_name,profile_path,discovered_at,profile_key)
             VALUES(1,'chrome','Default','/fixture','','chrome:Default')",
            (),
        )?;
        for id in 1..=2004_i64 {
            // Keep the deliberately low-ranked revisit and the four signal leaders together.
            let url = if id < 2000 {
                format!("https://r-{}.example/{id:04}", id % 20)
            } else {
                format!("https://rank.example/{id:04}")
            };
            s.execute(
                "INSERT INTO pages(id,url,canonical_url) VALUES(?1,?2,?2)",
                params![id, url.clone()],
            )?;
            s.execute(
                "INSERT INTO search_documents
                 (page_id,url,title,search_terms,normalized_url,normalized_title,
                  normalized_search_terms,cjk_grams,compact_text,updated_at)
                 VALUES(?1,?2,'','',?2,'','','','','')",
                params![id, url.clone()],
            )?;
            let visits = if id == 2002 { 50 } else { 1 };
            let time = if id == 2001 { chrono::Utc::now().timestamp_millis() } else { 1 };
            s.execute(
                "INSERT INTO search_document_profiles
                 (page_id,source_profile_id,visible_visit_count,newest_visit_ms)
                 VALUES(?1,1,?2,?3)",
                params![id, visits, time],
            )?;
            if id == 2003 {
                s.execute(
                    "INSERT INTO url_annotations(url,canonical_url,notes,created_at,updated_at)
                     VALUES(?1,?1,'note','','')",
                    [url.clone()],
                )?;
            }
            if id == 2004 {
                s.execute(
                    "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
                    [url],
                )?;
            }
        }
        Ok(())
    })
    .unwrap();
    v
}

#[test]
fn current_and_cooling_pages_leave_room_for_the_next_best() {
    let v = ranked_archive();
    let db = TestDatabase::new(&v, Db::Intelligence);
    for id in [2001, 2002] {
        let url = format!("https://rank.example/{id}");
        let job = enqueue_native(&db, &payload(&url, id)).unwrap();
        if id == 2001 {
            execute_content_fetch_job_with_fetcher(&v, job, &OfflineStubFetcher).unwrap();
        } else {
            execute_content_fetch_job_with_fetcher(&v, job, &FakeFetcher::new()).unwrap();
        }
    }
    for size in [37, 2000] {
        enqueue_content_fetch_working_set(&v, size).unwrap();
        assert_eq!(batch(&v), 2000);
        assert_eq!(left(&v), 2002);
        assert_eq!(
            number(
                &v,
                "SELECT COUNT(*) FROM intelligence_jobs WHERE state='queued'
            AND canonical_url IN ('https://rank.example/2003','https://rank.example/2004')"
            ),
            2
        );
    }
}

#[test]
fn semantic_candidates_remain_uncapped_and_manual_offers_cannot_overfill() {
    let v = ranked_archive();
    let estimate = crate::ai::estimate_reembed(
        &v,
        &Default::default(),
        chrono::Utc::now().timestamp_millis(),
        crate::ReembedScope::WorkingSet,
    )
    .unwrap();
    assert_eq!(estimate.page_count, 2004);
    enqueue_content_fetch_working_set(&v, 500).unwrap();
    crate::enqueue_content_fetch_now(
        &v,
        &crate::ContentFetchNowRequest {
            history_id: None,
            profile_id: None,
            url: "https://new.example/page".into(),
            title: None,
        },
    )
    .unwrap();
    assert_eq!(batch(&v), 2000);
    assert_eq!(
        number(
            &v,
            "SELECT COUNT(*) FROM intelligence_jobs WHERE state='queued' AND canonical_url>='https://rank.example/2001'"
        ),
        4
    );
}

/// Rows of the current batch, which Settings no longer shows on their own.
fn batch(v: &Vault) -> i64 {
    number(
        v,
        "SELECT COUNT(*) FROM intelligence_jobs WHERE job_type='content-fetch' AND state='queued'",
    )
}

fn left(v: &Vault) -> i64 {
    crate::page_summary_progress(v, "2000".into(), "2100".into()).unwrap().left
}

#[test]
fn a_failed_batch_does_not_end_or_repeat_the_run() {
    let v = ranked_archive();
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    // Advance to the last claim of a batch without spending 1,999 site tokens.
    v.write(Db::Intelligence, Priority::Batch, |s| {
        s.execute(
            "UPDATE intelligence_jobs SET state='failed',finished_at=?1
            WHERE state='queued' AND canonical_url<>'https://rank.example/2004'",
            [crate::utils::now_rfc3339()],
        )?;
        s.execute("UPDATE intelligence_jobs SET payload_json='{' WHERE state='queued'", ())?;
        Ok(())
    })
    .unwrap();
    assert!(drain_one_content_fetch_job(&v).unwrap());
    assert_eq!(left(&v), 4);
    assert!(drain_one_content_fetch_job(&v).unwrap());
    assert_eq!(left(&v), 3);
    assert_eq!(number(&v, "SELECT count(*) FROM intelligence_jobs WHERE state='failed'"), 2000);
    crate::cancel_page_summaries(&v).unwrap();
    crate::finish_page_summary_backlog(&v).unwrap();
    assert_eq!(left(&v), 0);
    assert!(!drain_one_content_fetch_job(&v).unwrap());
}

#[test]
fn a_held_full_batch_cannot_hide_another_site() {
    let v = ranked_archive();
    let slow = unique_host("crowded");
    let url = format!("https://{slow}/");
    v.write(Db::Archive, Priority::Batch, move |s| {
        s.execute("UPDATE pages SET canonical_url=?1||id,url=?1||id WHERE id<=2000", [url])?;
        s.execute(
            "UPDATE search_document_profiles SET visible_visit_count=200 WHERE page_id<=2000",
            (),
        )?;
        s.execute("DELETE FROM star", ())?;
        s.execute("DELETE FROM url_annotations", ())?;
        Ok(())
    })
    .unwrap();
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    assert_eq!(batch(&v), 124);
    hold_host(&slow, Duration::from_secs(3600));
    assert!(drain_one_content_fetch_job(&v).unwrap());
    assert_eq!(left(&v), 2003);
    assert_eq!(
        number(
            &v,
            "SELECT count(*) FROM intelligence_jobs WHERE state='succeeded' AND canonical_url LIKE 'https://rank.example/%'"
        ),
        1
    );
    for _ in 0..3 {
        assert!(drain_one_content_fetch_job(&v).unwrap());
    }
    assert!(!drain_one_content_fetch_job(&v).unwrap());
    assert_eq!(left(&v), 2000);
}

#[test]
fn lost_connection_pauses_every_site_without_a_negative_result() {
    let v = Vault::open_temp().unwrap().with_config(consenting_config());
    let url = "https://unplugged.example/a";
    let id = offer(&v, url);
    offer(&v, "https://also-wait.example/b");
    let offline = FakeFetcher::new().with_html(
        url,
        FetchOutcome::Failed {
            status: "connection".into(),
            http_status: None,
            detail: "no network route".into(),
        },
    );
    execute_content_fetch_job_with_fetcher(&v, id, &offline).unwrap();
    assert_eq!(content_fetch_settings(&v).unwrap().unavailable_pages, 0);
    assert_eq!(number(&v, "SELECT SUM(attempt) FROM intelligence_jobs WHERE state='queued'"), 0);
    assert_eq!(left(&v), 2);
    assert!(!drain_one_content_fetch_job(&v).unwrap());
    assert!(content_fetch_schedule_eta_secs(&v).unwrap().is_some());
    v.write(Db::Intelligence, Priority::Batch, |s| {
        s.execute(
            "UPDATE intelligence_jobs SET scheduled_at='2000-01-01T00:00:00Z' WHERE state='queued'",
            (),
        )?;
        Ok(())
    })
    .unwrap();
    for _ in 0..2 {
        assert!(drain_one_content_fetch_job(&v).unwrap());
    }
    assert_eq!(left(&v), 0);
}

#[test]
fn dead_hosts_do_not_mean_the_computer_is_offline() {
    let v = Vault::open_temp().unwrap().with_config(consenting_config());
    for n in 0..8 {
        let id = offer(&v, &format!("https://dead-{n}.example/"));
        execute_content_fetch_job_with_fetcher(&v, id, &FakeFetcher::new()).unwrap();
    }
    assert_eq!(content_fetch_settings(&v).unwrap().unavailable_pages, 8);
    assert_eq!(
        number(
            &v,
            "SELECT count(*) FROM page_content_enrichments WHERE fetch_status='fetch-error' AND refetch_after IS NOT NULL"
        ),
        8
    );
    assert_eq!(left(&v), 0);
}

#[test]
fn a_small_backup_promotes_a_revisit_without_counting_it_twice() {
    let v = ranked_archive();
    v.write(Db::Archive, Priority::Batch,|s|{
        s.execute("INSERT INTO urls(id,page_id,url,source_profile_id,created_by_run_id,first_visit_ms,first_visit_iso,last_visit_ms,last_visit_iso)
            SELECT id,id,url,1,0,1,'',1,'' FROM pages",())?;
        s.execute("INSERT INTO visits(url_id,source_profile_id,created_by_run_id,visit_time_ms,visit_time_iso)
            SELECT id,1,0,1,'' FROM urls",())?;
        Ok(())
    }).unwrap();
    enqueue_content_fetch_working_set(&v, 128).unwrap();
    v.write(Db::Archive,Priority::Batch,|s|{
        s.execute("UPDATE search_document_profiles SET visible_visit_count=50 WHERE page_id=2000",())?;
        s.execute("INSERT INTO visits(url_id,source_profile_id,created_by_run_id,visit_time_ms,visit_time_iso) VALUES(2000,1,0,2,''),(2000,1,0,3,'')",())?;
        Ok(())
    }).unwrap();
    v.store().capture_query_plans(Db::Archive, true).unwrap();
    crate::reoffer_archived_candidates(&v).unwrap();
    assert_eq!(
        number(
            &v,
            "SELECT COUNT(*) FROM intelligence_jobs WHERE canonical_url='https://rank.example/2000' AND state='queued'"
        ),
        1
    );
    assert_eq!(left(&v), 2004);
    for plan in v.store().take_query_plans(Db::Archive).unwrap() {
        for step in plan.steps {
            assert!(
                !step.starts_with("SCAN pages") && !step.starts_with("SCAN visits"),
                "{step}: {}",
                plan.sql
            );
        }
    }
}

#[test]
fn fresh_batches_skip_cooling_results_and_retry_when_due() {
    let v = ranked_archive();
    let url = "https://rank.example/2004";
    let job =
        enqueue_native(&TestDatabase::new(&v, Db::Intelligence), &payload(url, 2004)).unwrap();
    execute_content_fetch_job_with_fetcher(&v, job, &FakeFetcher::new()).unwrap();
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    assert_eq!(left(&v), 2003);
    v.write(Db::Intelligence, Priority::Batch, |s| {
        s.execute("UPDATE page_content_enrichments SET refetch_after='2000-01-01T00:00:00Z'", ())?;
        Ok(())
    })
    .unwrap();
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    assert_eq!(left(&v), 2004);
    assert_eq!(
        number(
            &v,
            "SELECT COUNT(*) FROM intelligence_jobs WHERE canonical_url='https://rank.example/2004' AND state='queued'"
        ),
        1
    );
}

mod passes;
