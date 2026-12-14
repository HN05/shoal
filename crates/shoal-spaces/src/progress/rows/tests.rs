use super::*;
use crate::state::BlockerKind;
use shoal_protocol::progress::{PlanStep, StepState};

/// Progress as its records keep it, which takes every part of its shape.
pub(super) fn progress() -> Vec<StoredProgress> {
    let issue = "https://example.com/o/r/issues/1";
    let pr = "https://example.com/o/r/pulls/2";
    let assigned = "https://example.com/o/r/issues/42";
    let mut blockers = vec![
        serde_json::json!({"kind": "issue", "target": issue, "name": issue, "reason": "waits"}),
        serde_json::json!({"kind": "pr", "target": pr, "name": pr, "reason": "waits",
            "lookup_failed": "503", "step_key": "1"}),
        serde_json::json!({"kind": "space", "target": "t", "name": "n", "reason": "r",
            "step_name": "Fix"}),
    ];
    for kind in ["launch", "ci_run", "setup"] {
        blockers.push(serde_json::json!({"kind": kind, "target": "t", "name": "n", "reason": "r"}));
    }
    let dependencies = ["writing", "written", "existing"]
        .map(|state| serde_json::json!({"dependency": {"issue": assigned, "state": state}}));
    let sections = ["listing", "listed"]
        .map(|state| serde_json::json!({"section": {"issue": assigned, "state": state}}));
    let shoal_only = ["setting", "unassigned", "own_issue"]
        .map(|reason| serde_json::json!({"shoal_only": {"reason": reason}}));
    for recorded in dependencies.into_iter().chain(sections).chain(shoal_only) {
        blockers.push(
            serde_json::json!({"kind": "issue", "target": issue, "name": issue,
            "reason": "waits", "recorded": recorded}),
        );
    }
    let samples = serde_json::json!([
        {"space_id": "space-0", "status": "Reproduced", "steps": [
            {"name": "Read", "state": "done", "key": "1"},
            {"name": "Fix", "state": "active"},
            {"name": "Test", "state": "pending"},
        ], "blockers": blockers, "updated_at": 1, "published": true},
        {"space_id": "space-1", "ignored_dependencies": [pr], "issue_waits": {(assigned): [["issue", issue]]}, "updated_at": 1},
    ]);
    serde_json::from_value(samples).unwrap()
}

fn blocker(kind: BlockerKind, target: &str, step: Option<StepRef>) -> PlanBlocker {
    let blocker = RecordedBlocker {
        kind,
        target: target.into(),
        name: target.into(),
        reason: "waits".into(),
        lookup_failed: (kind == BlockerKind::Pr).then(|| "503".into()),
    };
    PlanBlocker { blocker, step }
}

#[test]
fn a_plan_round_trips_through_its_record() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let id = SpaceId::from("space");
    let plan = Plan {
        status: Some("waiting".into()),
        steps: vec![PlanStep {
            name: "build".into(),
            state: StepState::Active,
            key: Some("b".into()),
        }],
        ignored_dependencies: ["ignored".into()].into(),
        issue_waits: [("assigned".into(), vec![(BlockerKind::Issue, "u1".into())])].into(),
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
    write(db, &id, &plan, UnixTime::from_seconds(5));
    assert_eq!(
        stored(&db.state(), &id),
        Some((plan.clone(), UnixTime::from_seconds(5)))
    );
    let fewer = Plan {
        blockers: plan.blockers[1..].to_vec(),
        ..plan
    };
    write(db, &id, &fewer, UnixTime::from_seconds(6));
    assert_eq!(stored(&db.state(), &id).map(|(plan, _)| plan), Some(fewer));
    Ok(())
}

#[test]
fn a_blocker_names_its_step_by_key_or_by_name_but_not_both() {
    let blocker = |step: serde_json::Value| {
        let mut json = serde_json::json!({"kind": "space", "target": "t", "name": "n",
            "reason": "r"});
        json.as_object_mut()
            .unwrap()
            .extend(step.as_object().unwrap().clone());
        serde_json::from_value::<StoredBlocker>(json)
    };
    assert!(blocker(serde_json::json!({"step_key": "1"})).is_ok());
    assert!(blocker(serde_json::json!({"step_name": "Fix"})).is_ok());
    assert!(blocker(serde_json::json!({"step_key": "1", "step_name": "Fix"})).is_err());
}
