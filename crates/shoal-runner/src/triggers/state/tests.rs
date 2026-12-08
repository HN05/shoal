use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::triggers::{RunOrigin, RunOutcome, TriggerRun};

use super::{State, forget_repository, keep_key, keep_subject, record, state, subjects};
use crate::time::UnixTime;

#[test]
fn forgetting_a_repository_drops_its_triggers_state_alone() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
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
    let space = shoal_ids::space_ids::SpaceId::from("space");
    for scope in ["gone", "kept", "global"] {
        state(db, scope, "nightly", now);
        record(db, scope, "nightly", &run, None);
        keep_key(db, scope, "nightly", "issue-12", now);
        keep_subject(db, scope, "nightly", "subject", &space);
        let issue = "https://forge.example/team/repo/issues/12".parse()?;
        crate::triggers::unowned::clock::track(db, scope, "nightly", &[issue].into(), now);
        let pr = "https://forge.example/team/repo/pulls/7".parse()?;
        super::consumptions::take(db, scope, "nightly", &pr, now);
    }
    forget_repository(db, &RepositoryId::from("gone".to_owned()))?;
    let kept = db.state();
    let keys = super::records::keys(&kept);
    for scope in ["gone", "kept", "global"] {
        let held = [
            super::records::state(&kept, scope, "nightly").is_some(),
            !super::records::runs(&kept, scope, "nightly").is_empty(),
            keys.iter().any(|key| key.scope == scope),
            !subjects(&kept, scope, "nightly").is_empty(),
            !crate::triggers::unowned::clock::tracked(&kept, scope, "nightly").is_empty(),
            !super::consumptions::taken(&kept, scope, "nightly").is_empty(),
        ];
        assert_eq!(held, [scope != "gone"; 6], "{scope}");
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
