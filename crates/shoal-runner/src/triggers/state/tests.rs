use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::test_support;
use shoal_protocol::triggers::{RunOrigin, RunOutcome, TriggerRun};

use super::{Waiting, forget_repository, keep_key, record, state};
use crate::time::UnixTime;

/// Queued runs' launches as their rows keep them, which take every part of
/// their shape.
pub(super) fn waiting() -> Vec<Waiting> {
    let keys = [Some("issue-12".to_owned()), None].into_iter().cycle();
    (test_support::launches().into_iter().zip(keys))
        .map(|(launch, key)| Waiting { launch, key })
        .collect()
}

#[test]
fn forgetting_a_repository_drops_its_triggers_state_alone() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let now = UnixTime::now();
    let run = TriggerRun {
        at: now,
        origin: RunOrigin::Manual,
        outcome: RunOutcome::Skipped,
        reason: None,
        space_id: None,
        queue_entry: None,
        issue: None,
    };
    for scope in ["gone", "kept", "global"] {
        state(db, scope, "nightly", now)?;
        record(db, scope, "nightly", &run, None)?;
        keep_key(db, scope, "nightly", "issue-12", now)?;
        db.execute(
            "INSERT INTO trigger_issues(scope,name,url,unowned_since) VALUES (?1,'nightly','u',0)",
            [scope],
        )?;
    }
    forget_repository(db, &RepositoryId::from("gone".to_owned()))?;
    for table in [
        "trigger_states",
        "trigger_runs",
        "trigger_keys",
        "trigger_issues",
    ] {
        let scopes: Vec<String> = db
            .prepare(&format!("SELECT scope FROM {table} ORDER BY scope"))?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(scopes, ["global", "kept"], "{table}");
    }
    Ok(())
}
