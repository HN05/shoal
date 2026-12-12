use rusqlite::Connection;
use serde_json::json;
use shoal_protocol::{
    hub::directory::{Report, SpaceSummary},
    space_state::{SpaceSnapshot, SpaceState},
    transfer::MovePhase,
};

use super::*;

fn member(name: &str) -> MemberId {
    MemberId::from(name.to_owned())
}

/// `desk`'s report of the space `a`, which a move in `phase` carries away,
/// or none.
fn desk_reports(db: &mut Connection, phase: Option<MovePhase>) {
    let snapshot = SpaceSnapshot {
        moving: phase,
        ..SpaceSnapshot::chat()
    };
    let space: SpaceSummary =
        serde_json::from_value(json!({"id": "a", "number": 1, "name": "a", "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "moving"}))
            .unwrap();
    let space = SpaceSummary {
        space_state: Some(SpaceState::of(&snapshot)),
        ..space
    };
    let tx = crate::test_support::write(db).unwrap();
    records::apply(&tx, &member("desk"), Report::Whole(vec![space])).unwrap();
    tx.commit().unwrap();
}

/// `machine`'s restore claim of the space `a`, committed when granted.
fn restore_claim(db: &mut Connection, machine: &str) -> Result<()> {
    let tx = crate::test_support::write(db).unwrap();
    claim(&tx, &member(machine), &SpaceId::from("a".to_owned()))?;
    tx.commit().unwrap();
    Ok(())
}

#[test]
fn a_restore_claims_a_space_its_listed_machine_moved_away() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "spare"]);
    desk_reports(&mut db, Some(MovePhase::Delivered));
    restore_claim(&mut db, "laptop").unwrap();
    let tx = crate::test_support::write(&mut db).unwrap();
    let a = SpaceId::from("a".to_owned());
    assert_eq!(
        space_claims::claimant(&tx.state(), &a),
        Some(member("laptop"))
    );
}

#[test]
fn a_second_restore_of_a_claimed_space_is_refused() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop", "spare"]);
    desk_reports(&mut db, Some(MovePhase::Delivered));
    restore_claim(&mut db, "laptop").unwrap();
    let refused = restore_claim(&mut db, "spare").unwrap_err().to_string();
    assert!(refused.contains("claims the space"), "{refused}");
}

#[test]
fn a_restore_of_a_space_its_listed_machine_still_runs_is_refused() {
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    desk_reports(&mut db, Some(MovePhase::Delivering));
    let refused = restore_claim(&mut db, "laptop").unwrap_err().to_string();
    assert!(refused.contains("runs the space"), "{refused}");
}

#[test]
fn a_restore_refuses_only_another_machine_s_listing_or_claim() {
    let (laptop, desk) = (member("laptop"), member("desk"));
    let held = |listed: Option<(&MemberId, bool)>, claimant: Option<&MemberId>| Held {
        listed: listed.map(|(owner, moved_away)| (owner.clone(), moved_away)),
        claimant: claimant.cloned(),
    };
    assert_eq!(refusal(&laptop, &held(None, None)), None);
    assert_eq!(refusal(&laptop, &held(Some((&desk, true)), None)), None);
    assert_eq!(
        refusal(&laptop, &held(Some((&laptop, false)), Some(&laptop))),
        None
    );
    assert_eq!(
        refusal(&laptop, &held(Some((&desk, false)), None)),
        Some(Refused::Runs(desk.clone()))
    );
    assert_eq!(
        refusal(&laptop, &held(Some((&desk, true)), Some(&desk))),
        Some(Refused::Claims(desk))
    );
}
