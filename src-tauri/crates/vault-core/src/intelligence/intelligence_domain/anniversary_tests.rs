//! Anniversary counts must include a session already open at midnight, in the published
//! navigation generation for each requested profile, without reading the rest of the archive.
use super::ANNIVERSARY_DEEP_DIVES;
use crate::Vault;
use vault_store::{Db, Priority, params};

#[test]
fn anniversary_count_agrees_with_interval_overlap() {
    const DAY: i64 = 86_400_000;
    let vault = Vault::open_temp_with_key(None).unwrap();
    let sessions = [
        ("a", 4, -3 * DAY, -1, 1),
        ("a", 4, 0, 1, 1),
        ("a", 4, DAY - 1, DAY + 1, 1),
        ("a", 4, 2 * DAY, 4 * DAY, 0),
        ("a", 4, 5 * DAY, 9 * DAY, 1),
        ("b", 2, -2 * DAY, 0, 1),
        ("b", 2, DAY / 2, DAY, 0),
        ("b", 2, 2 * DAY, 5 * DAY, 1),
        // Each generation below is unpublished for this profile.
        ("a", 2, -DAY, DAY, 1),
        ("b", 4, 1, 3, 1),
        ("empty", 7, 0, DAY, 1),
    ];
    const OVERLAP: &str = "SELECT COUNT(*) FROM intelligence_generations g JOIN sessions_rows r
        ON r.profile_id=g.profile_id AND r.generation=g.navigation
        WHERE (?1 IS NULL OR g.profile_id=?1) AND r.is_deep_dive=1
          AND r.last_visit_ms>=?2 AND r.first_visit_ms<?3";
    vault
        .store()
        .write(Db::Intelligence, Priority::Batch, move |s| {
            s.execute(
                "INSERT INTO intelligence_generations(profile_id,navigation)
             VALUES('a',4),('b',2),('empty',8)",
                (),
            )?;
            for (id, (profile, generation, start, end, deep)) in sessions.into_iter().enumerate() {
                s.execute(
                    "INSERT INTO sessions_rows(session_id,profile_id,generation,first_visit_ms,
                 last_visit_ms,is_deep_dive,visit_count,search_count,domain_count,computed_at)
                 VALUES(?1,?2,?3,?4,?5,?6,1,0,1,'')",
                    params![id.to_string(), profile, generation, start, end, deep],
                )?;
            }
            for profile in [None, Some("a"), Some("b"), Some("empty"), Some("missing")] {
                for day in -4..=10 {
                    let count = |sql| {
                        s.query_one(sql, params![profile, day * DAY, (day + 1) * DAY], |r| {
                            Ok(r.get::<i64>(0)?)
                        })
                    };
                    assert_eq!(
                        count(ANNIVERSARY_DEEP_DIVES)?,
                        count(OVERLAP)?,
                        "{profile:?} day {day}"
                    );
                }
            }
            Ok(())
        })
        .unwrap();
}

#[test]
fn anniversary_plan_limits_sessions_by_generation_profile_and_day() {
    let vault = Vault::open_temp_with_key(None).unwrap();
    vault
        .store()
        .read(Db::Intelligence, |s| {
            let plan = s.query(
                &format!("EXPLAIN QUERY PLAN {ANNIVERSARY_DEEP_DIVES}"),
                params![None::<String>, 0_i64, 86_400_000_i64],
                |r| Ok(r.get::<String>(3)?),
            )?;
            let seeks: Vec<_> =
                plan.iter().filter(|line| line.contains("idx_anniversary_deep_dives")).collect();
            assert_eq!(seeks.len(), 2, "{plan:?}");
            assert!(
                seeks.iter().all(|s| s.contains("generation=?") && s.contains("profile_id=?")),
                "{plan:?}"
            );
            assert!(
                seeks
                    .iter()
                    .any(|s| s.contains("first_visit_ms>=?") && s.contains("first_visit_ms<?")),
                "{plan:?}"
            );
            assert!(!plan.iter().any(|s| s.contains("SORT")), "{plan:?}");
            Ok(())
        })
        .unwrap();
}
