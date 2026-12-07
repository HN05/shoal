use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::triggers::{RunOrigin, RunOutcome, TriggerRun};

use super::{State, forget_repository, keep_key, record, state};
use crate::time::UnixTime;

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
        item: None,
    };
    for scope in ["gone", "kept", "global"] {
        state(db, scope, "nightly", now)?;
        record(db, scope, "nightly", &run, None)?;
        keep_key(db, scope, "nightly", "issue-12", now)?;
        let issue = "https://forge.example/team/repo/issues/12".parse()?;
        crate::triggers::unowned::clock::track(db, scope, "nightly", &[issue].into(), now)?;
        let pr = "https://forge.example/team/repo/pulls/7".parse()?;
        super::consumptions::take(db, scope, "nightly", &pr, now)?;
    }
    forget_repository(db, &RepositoryId::from("gone".to_owned()))?;
    for table in [
        "trigger_states",
        "trigger_runs",
        "trigger_keys",
        "trigger_issues",
        "trigger_consumptions",
    ] {
        let scopes: Vec<String> = db
            .prepare(&format!("SELECT scope FROM {table} ORDER BY scope"))?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        assert_eq!(scopes, ["global", "kept"], "{table}");
    }
    Ok(())
}

#[test]
fn a_resumed_trigger_counts_from_its_resume_and_a_paused_one_keeps_its_count() {
    let at = UnixTime::from_seconds;
    let active = State::new(at(10));
    let paused = active.paused_as(true, at(20)).unwrap();
    assert_eq!((paused.paused, paused.counted_from), (true, at(10)));
    let resumed = paused.paused_as(false, at(30)).unwrap();
    assert_eq!((resumed.paused, resumed.counted_from), (false, at(30)));
    assert_eq!(resumed.paused_as(false, at(40)), None);
}
