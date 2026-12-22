//! Regression cases for pass boundaries, site limits and unanswered requests.
//! All responses come from the production runner's offline fetcher seam.
use super::*;
use crate::{advance_content_fetch, prepare_page_summary_backlog, reoffer_archived_candidates};

fn archive() -> Vault {
    Vault::open_temp().unwrap().with_config(consenting_config())
}

fn star(v: &Vault, url: &str) {
    seed_page(v, url);
    let url = url.to_owned();
    v.write(Db::Archive, Priority::Batch, move |s| {
        s.execute(
            "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
            [url],
        )?;
        Ok(())
    })
    .unwrap();
}

fn edit(v: &Vault, sql: &'static str) {
    v.write(Db::Intelligence, Priority::Batch, move |s| {
        s.execute(sql, ())?;
        Ok(())
    })
    .unwrap()
}

fn fail(v: &Vault, url: &str, http_status: Option<i64>) {
    let id = offer(v, url);
    let transport = FakeFetcher::new().with_html(
        url,
        FetchOutcome::Failed {
            status: "fetch-error".into(),
            http_status,
            detail: "fixture".into(),
        },
    );
    execute_content_fetch_job_with_fetcher(v, id, &transport).unwrap();
}

#[test]
fn upgrade_skips_prior_attempts_but_a_deliberate_pass_takes_due_pages() {
    let v = archive();
    for name in ["expired", "old-version", "cooling", "new"] {
        let url = format!("https://upgrade-{name}.example/a");
        star(&v, &url);
        if name != "new" {
            fail(&v, &url, Some(404));
        }
    }
    edit(&v,"UPDATE page_content_enrichments SET fetched_at='2020-01-01T00:00:00Z',
         refetch_after=CASE WHEN canonical_url LIKE '%expired%' THEN '2020-01-03T00:00:00Z' ELSE refetch_after END,
         extractor_version=CASE WHEN canonical_url LIKE '%old-version%' THEN 0 ELSE extractor_version END");
    prepare_page_summary_backlog(&v).unwrap();
    assert_eq!(left(&v), 1);
    assert!(drain_one_content_fetch_job(&v).unwrap());
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    assert_eq!(left(&v), 2);
}

#[test]
fn a_late_refill_cannot_retry_a_page_from_this_pass() {
    let v = archive();
    for id in 0..121 {
        star(&v, &format!("https://long-pass.example/{id:03}"));
    }
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    let id = crate::intelligence_runtime::next_queued_content_fetch_job(&v).unwrap().unwrap();
    execute_content_fetch_job_with_fetcher(&v, id, &FakeFetcher::new()).unwrap();
    // Two days have passed since this failure, but the pass began even earlier.
    edit(
        &v,
        "UPDATE page_content_enrichments SET fetched_at='2020-01-02T00:00:00Z',refetch_after='2020-01-04T00:00:00Z'",
    );
    edit(
        &v,
        r#"UPDATE intelligence_jobs SET artifact_json=json_set(artifact_json,'$.started','2020-01-01T00:00:00Z','$.outside',1)
        WHERE state='tracking'"#,
    );
    edit(
        &v,
        "UPDATE intelligence_jobs SET state='failed',finished_at='2020-01-03T00:00:00Z'
        WHERE state='queued' AND canonical_url NOT LIKE '%/120'",
    );
    edit(&v, "DELETE FROM intelligence_jobs WHERE state='queued'");
    assert!(advance_content_fetch(&v).unwrap());
    assert_eq!(left(&v), 1);
    assert_eq!(
        number(
            &v,
            "SELECT count(*) FROM intelligence_jobs WHERE state='queued' AND canonical_url LIKE '%/120'"
        ),
        1
    );
}

#[test]
fn an_idle_open_ignores_old_retry_alarms_but_a_revisit_can_retry() {
    let v = archive();
    let url = "https://again.example/a";
    star(&v, url);
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    fail(&v, url, None);
    edit(
        &v,
        "UPDATE page_content_enrichments SET fetched_at='2020-01-01T00:00:00Z',refetch_after='2020-01-03T00:00:00Z'",
    );
    edit(
        &v,
        "UPDATE intelligence_jobs SET artifact_json=json_set(artifact_json,'$.retry',1,'$.versions',json('[]')) WHERE state='tracking'",
    );
    v.store().capture_query_plans(Db::Archive, true).unwrap();
    prepare_page_summary_backlog(&v).unwrap();
    assert_eq!(left(&v), 0);
    assert!(
        v.store()
            .take_query_plans(Db::Archive)
            .unwrap()
            .iter()
            .all(|p| !p.sql.contains("search_document_profiles"))
    );
    visits(&v, 1, 1);
    reoffer_archived_candidates(&v).unwrap();
    assert_eq!(left(&v), 1);
}

fn visits(v: &Vault, lo: i64, hi: i64) {
    v.write(Db::Archive,Priority::Batch,move|s|{
        if lo<=2{
            s.execute("INSERT INTO source_profiles(id,browser_kind,profile_name,profile_path,discovered_at,profile_key) VALUES(1,'chrome','Default','/fixture','','fixture')",())?;
        }
        s.execute("INSERT INTO urls(id,page_id,url,source_profile_id,created_by_run_id,first_visit_ms,first_visit_iso,last_visit_ms,last_visit_iso)
            SELECT id,id,url,1,0,1,'',1,'' FROM pages WHERE id BETWEEN ?1 AND ?2",params![lo,hi])?;
        s.execute("INSERT INTO visits(url_id,source_profile_id,created_by_run_id,visit_time_ms,visit_time_iso)
            SELECT id,1,0,1,'' FROM urls WHERE id BETWEEN ?1 AND ?2",params![lo,hi])?;
        Ok(())
    }).unwrap();
}

#[test]
fn a_site_gets_its_best_120_even_across_two_backups() {
    let v = archive();
    prepare_page_summary_backlog(&v).unwrap();
    for n in (0..180).rev() {
        star(&v, &format!("https://delta.example/{n:03}"));
    }
    visits(&v, 1, 100);
    reoffer_archived_candidates(&v).unwrap();
    visits(&v, 101, 180);
    reoffer_archived_candidates(&v).unwrap();
    assert_eq!(left(&v), 180);
    assert_eq!(batch(&v), 120);
    assert_eq!(
        number(
            &v,
            "SELECT count(*) FROM intelligence_jobs WHERE state='queued' AND canonical_url<'https://delta.example/120'"
        ),
        120
    );
}

#[test]
fn a_held_batch_gets_a_deadline_and_an_empty_batch_refills_immediately() {
    let v = archive();
    v.write(Db::Archive, Priority::Batch, |s| {
        for n in 0..18 {
            for i in 0..120 {
                let url = format!("https://held-{n:02}.example/{i}");
                s.execute("INSERT INTO pages(url,canonical_url) VALUES(?1,?1)", [url.clone()])?;
                s.execute(
                    "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
                    [url],
                )?;
            }
        }
        Ok(())
    })
    .unwrap();
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    for n in 0..18 {
        hold_host(&format!("held-{n:02}.example"), Duration::from_secs(3600));
    }
    // The persisted selection instant defines the wake, even for the omitted site.
    let at = number(
        &v,
        "SELECT json_extract(artifact_json,'$.counted_at') FROM intelligence_jobs WHERE state='tracking'",
    );
    let progress = crate::page_summary_progress(&v, "2000".into(), "2100".into()).unwrap();
    assert_eq!(progress.next_attempt_at, Some(at + 900_000));
    assert!(!advance_content_fetch(&v).unwrap());
    edit(
        &v,
        "UPDATE intelligence_jobs SET artifact_json=json_set(artifact_json,'$.counted_at',0) WHERE state='tracking'",
    );
    assert!(advance_content_fetch(&v).unwrap());
    assert!(!advance_content_fetch(&v).unwrap());
    edit(
        &v,
        "UPDATE intelligence_jobs SET state='failed',finished_at='2099-01-01T00:00:00Z' WHERE state='queued'",
    );
    assert!(advance_content_fetch(&v).unwrap());
    assert_eq!(left(&v), 160);
}

#[test]
fn unresolved_selection_does_not_leave_a_phantom_tail() {
    let v = archive();
    v.write(Db::Archive, Priority::Batch, |s| {
        for n in 0..300 {
            let url = format!("https://gone-{}.example/{n}", n % 4);
            s.execute("INSERT INTO pages(url,canonical_url) VALUES(?1,?1)", [url.clone()])?;
            s.execute(
                "INSERT INTO star(entity_kind,entity_key,starred_at) VALUES('url',?1,'')",
                [url],
            )?;
        }
        Ok(())
    })
    .unwrap();
    // Remove all remaining candidates between the two publication chunks.
    let owner = std::sync::Arc::new(v);
    let weak = std::sync::Arc::downgrade(&owner);
    let once = std::sync::Once::new();
    owner.store().on_table_writes(&[(Db::Intelligence, &["INTELLIGENCE_JOBS"])], move |_| {
        if let Some(v) = weak.upgrade()
            && number(&v, "SELECT COUNT(*) FROM intelligence_jobs WHERE state='queued'") > 0
        {
            once.call_once(|| {
                v.write(Db::Archive, Priority::Batch, |s| {
                    s.execute("DELETE FROM pages", ())?;
                    Ok(())
                })
                .unwrap();
                edit(&v, "DELETE FROM intelligence_jobs WHERE state='queued'");
            });
        }
    });
    enqueue_content_fetch_working_set(&owner, 512).unwrap();
    assert_eq!(left(&owner), 0);
    assert!(!advance_content_fetch(&owner).unwrap());
}

#[test]
fn silence_is_per_archive_and_resets_on_any_http_response() {
    let v = archive();
    offer(&v, "https://later.example/a");
    let wait =
        || crate::page_summary_progress(&v, "2000".into(), "2100".into()).unwrap().waiting_for;
    for n in 0..12 {
        fail(&v, &format!("https://same-{}.example/{n}", n % 3), None);
    }
    assert_eq!(wait(), None);
    fail(&v, "https://answered.example/404", Some(404));
    for n in 0..9 {
        fail(&v, &format!("https://silent-{n}.example/a"), None);
    }
    assert_eq!(wait(), None);
    fail(&v, "https://tenth.example/a", None);
    assert_eq!(wait(), Some("connection"));
    assert_eq!(content_fetch_settings(&v).unwrap().unavailable_pages, 23);
    assert!(!advance_content_fetch(&v).unwrap());
    let other = archive();
    offer(&other, "https://different.example/a");
    assert!(advance_content_fetch(&other).unwrap());
    // Direct claims inject the outcomes of the next two attempts without sleeping.
    fail(&v, "https://tenth.example/b", None);
    assert_eq!(wait(), Some("connection"));
    fail(&v, "https://reply.example/429", Some(429));
    assert_eq!(wait(), None);
    fail(&v, "https://silent-new.example/a", None);
    assert_eq!(wait(), None);
}

#[test]
fn only_https_contributes_to_pass_and_visit_totals() {
    let v = archive();
    star(&v, "http://old.example/a");
    star(&v, "https://valid.example/a");
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    assert_eq!(left(&v), 1);
    assert!(advance_content_fetch(&v).unwrap());
    star(&v, "http://new.example/a");
    visits(&v, 1, 3);
    reoffer_archived_candidates(&v).unwrap();
    assert_eq!(left(&v), 0);
    assert_eq!(content_fetch_settings(&v).unwrap().unavailable_pages, 0);
}

#[test]
fn publication_without_a_request_has_no_site_limit() {
    let v = ranked_archive();
    let version = resolve_extractor("https://local-only.example/a").unwrap().version() as i64;
    v.write(Db::Archive, Priority::Batch, |s| {
        s.execute(
            "UPDATE pages SET canonical_url='https://local-only.example/'||id WHERE id<=130",
            (),
        )?;
        Ok(())
    })
    .unwrap();
    v.write(Db::Intelligence,Priority::Batch,move|s|{
        for id in 1..=130{
            s.execute("INSERT INTO page_content_enrichments(canonical_url,content_source,fetch_status,
                fetched_at,snippet_json,extraction_json,pipeline_version,extractor_version,enrichment_summary)
                VALUES(?1,'generic-readable','success','2020-01-01T00:00:00Z','[]','{}','1',?2,'published later')",
                params![format!("https://local-only.example/{id}"),version])?;
        }
        Ok(())
    }).unwrap();
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    assert_eq!(
        number(
            &v,
            "SELECT COUNT(*) FROM intelligence_jobs WHERE state='queued' AND json_extract(artifact_json,'$.contentStored')=1"
        ),
        130
    );
}

#[test]
fn an_older_unrelated_failure_does_not_join_a_large_visit_delta() {
    let v = archive();
    let old = "https://stay-out.example/old";
    star(&v, old);
    enqueue_content_fetch_working_set(&v, 512).unwrap();
    fail(&v, old, None);
    edit(
        &v,
        "UPDATE page_content_enrichments SET fetched_at='2020-01-01T00:00:00Z',refetch_after='2020-01-03T00:00:00Z'",
    );
    for n in 1..=121 {
        star(&v, &format!("https://new-only.example/{n:03}"));
    }
    visits(&v, 2, 123);
    reoffer_archived_candidates(&v).unwrap();
    assert_eq!(left(&v), 121);
    edit(
        &v,
        "UPDATE intelligence_jobs SET state='failed',finished_at='2099-01-01T00:00:00Z' WHERE state='queued'",
    );
    assert!(advance_content_fetch(&v).unwrap());
    assert_eq!(left(&v), 1);
    assert_eq!(
        number(
            &v,
            "SELECT count(*) FROM intelligence_jobs WHERE state='queued' AND canonical_url LIKE '%new-only%'"
        ),
        1
    );
}
