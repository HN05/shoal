use super::*;
use crate::state::BlockerKind;
use shoal_protocol::progress::{PlanStep, StepState};

/// Plans as their rows keep them, which take every part of their shape.
pub(super) fn plans() -> Vec<StoredPlan> {
    let samples = serde_json::json!([
        {"status": "Reproduced", "steps": [
            {"name": "Read", "state": "done", "key": "1"},
            {"name": "Fix", "state": "active"},
            {"name": "Test", "state": "pending"},
        ], "updated_at": 1},
        {"updated_at": 1},
    ]);
    serde_json::from_value(samples).unwrap()
}

/// Blockers as their rows keep them, which take every part of their shape.
pub(super) fn blockers() -> Vec<Blocker> {
    let issue = "https://example.com/o/r/issues/1";
    let pr = "https://example.com/o/r/pulls/2";
    let mut samples = vec![
        serde_json::json!({"kind": "issue", "target": issue, "name": issue, "reason": "waits"}),
        serde_json::json!({"kind": "pr", "target": pr, "name": pr, "reason": "waits",
            "lookup_failed": "503"}),
    ];
    for kind in ["space", "launch", "ci_run", "setup", "placement"] {
        samples.push(serde_json::json!({"kind": kind, "target": "t", "name": "n", "reason": "r"}));
    }
    let assigned = "https://example.com/o/r/issues/42";
    let dependencies = ["writing", "written", "existing"]
        .map(|state| serde_json::json!({"dependency": {"issue": assigned, "state": state}}));
    let refusals = [
        serde_json::json!("forge"),
        serde_json::json!("other_forge"),
        serde_json::json!({"kind": "issue"}),
        serde_json::json!({"kind": "pr"}),
        serde_json::json!({"kind": "ci"}),
        serde_json::json!("disabled"),
        serde_json::json!("plan"),
        serde_json::json!("cross_repository"),
    ];
    let shoal_only = (["setting", "unassigned"].map(|reason| serde_json::json!(reason)))
        .into_iter()
        .chain(refusals.map(|refusal| serde_json::json!({"refused": refusal})))
        .map(|reason| serde_json::json!({"shoal_only": {"reason": reason}}));
    for recorded in dependencies.into_iter().chain(shoal_only) {
        samples.push(
            serde_json::json!({"kind": "issue", "target": issue, "name": issue,
            "reason": "waits", "recorded": recorded}),
        );
    }
    (samples.into_iter())
        .map(|sample| serde_json::from_value(sample).unwrap())
        .collect()
}

fn blocker(kind: BlockerKind, target: &str, step: Option<StepRef>) -> Stored {
    let blocker = RecordedBlocker {
        kind,
        target: target.into(),
        name: target.into(),
        reason: "waits".into(),
        lookup_failed: (kind == BlockerKind::Pr).then(|| "503".into()),
        recorded: None,
    };
    Stored {
        item: Stored::item_of(&blocker),
        blocker,
        step,
    }
}

#[test]
fn a_plan_round_trips_through_its_record_and_blocker_rows() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let id = SpaceId::from("space");
    let plan = Plan {
        status: Some("waiting".into()),
        steps: vec![PlanStep {
            name: "build".into(),
            state: StepState::Active,
            key: Some("b".into()),
        }],
        blockers: vec![
            blocker(BlockerKind::Issue, "u1", None),
            blocker(BlockerKind::Pr, "u2", Some(StepRef::Key("b".into()))),
            blocker(
                BlockerKind::Space,
                "id",
                Some(StepRef::Name("build".into())),
            ),
        ],
    };
    write(db, &id, &plan, UnixTime::from_seconds(5))?;
    let record: String = db.query_row("SELECT record FROM space_progress", [], |row| row.get(0))?;
    assert!(!record.contains("blockers"), "{record}");
    assert_eq!(
        stored(db, &id)?,
        Some((plan.clone(), UnixTime::from_seconds(5)))
    );
    let fewer = Plan {
        blockers: plan.blockers[1..].to_vec(),
        ..plan
    };
    write(db, &id, &fewer, UnixTime::from_seconds(6))?;
    assert_eq!(stored(db, &id)?.map(|(plan, _)| plan), Some(fewer));
    Ok(())
}
