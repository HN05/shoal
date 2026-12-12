use rusqlite::Connection;
use serde_json::json;
use shoal_protocol::hub::directory::{Report, SpaceSummary};

use super::*;

fn database() -> Connection {
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    report(&mut db, "desk", "a");
    db
}

/// `member`'s report of its one space `id`.
fn report(db: &mut Connection, member: &str, id: &str) {
    let space = serde_json::from_value(json!({
        "id": id, "number": 1, "name": "moving", "kind": "chat", "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "working",
    }))
    .unwrap();
    let tx = crate::test_support::write(db).unwrap();
    let member = MemberId::from(member.to_owned());
    records::apply(&tx, &member, Report::Whole(vec![space])).unwrap();
    tx.commit().unwrap();
}

fn ids() -> (SpaceId, MemberId) {
    ("a".to_owned().into(), "laptop".to_owned().into())
}

#[test]
fn a_claim_records_its_ticket_once_and_refuses_a_fenced_one() {
    assert_eq!(claimed(None).unwrap(), Some(TicketOutcome::Claimed));
    assert_eq!(claimed(Some(TicketOutcome::Claimed)).unwrap(), None);
    let refused = claimed(Some(TicketOutcome::Fenced)).unwrap_err();
    assert!(
        refused.to_string().contains("gave the move up"),
        "{refused:#}"
    );
}

#[test]
fn a_settle_keeps_a_recorded_outcome_and_else_records_what_the_destination_holds() {
    use TicketOutcome::{Claimed, Fenced};
    assert_eq!(settled(Some(Claimed), false), (true, None));
    assert_eq!(settled(Some(Fenced), true), (false, None));
    assert_eq!(settled(None, true), (true, Some(Claimed)));
    assert_eq!(settled(None, false), (false, Some(Fenced)));
}

#[test]
fn a_move_settled_unclaimed_refuses_the_later_claims_of_its_ticket_alone() {
    let mut db = database();
    let (space, laptop) = ids();
    let (settled, next) = (MoveTicket::generate(), MoveTicket::generate());
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(!settle(&tx, &space, &laptop, &settled).unwrap());
    assert!(record_claim(&tx, &laptop, &space, &settled).is_err());
    record_claim(&tx, &laptop, &space, &next).unwrap();
}

#[test]
fn a_move_settles_as_arrived_once_its_destination_claimed_with_the_ticket() {
    let mut db = database();
    let (space, laptop) = ids();
    let ticket = MoveTicket::generate();
    let tx = crate::test_support::write(&mut db).unwrap();
    record_claim(&tx, &laptop, &space, &ticket).unwrap();
    // A claim repeated after its answer went missing still stands.
    record_claim(&tx, &laptop, &space, &ticket).unwrap();
    assert!(settle(&tx, &space, &laptop, &ticket).unwrap());
    assert!(settle(&tx, &space, &laptop, &ticket).unwrap());
}

#[test]
fn a_move_settles_as_arrived_once_its_destination_owns_the_space() {
    let mut db = database();
    let (space, laptop) = ids();
    let tx = crate::test_support::write(&mut db).unwrap();
    super::super::space_claims::claim(&tx, &laptop, &space).unwrap();
    let ticket = MoveTicket::generate();
    assert!(settle(&tx, &space, &laptop, &ticket).unwrap());
    // Its outcome is recorded, so the ticket's claim stands.
    record_claim(&tx, &laptop, &space, &ticket).unwrap();
    tx.commit().unwrap();
    // Its report spends the claim, and it owns the space from then on.
    report(&mut db, "laptop", "a");
    let tx = crate::test_support::write(&mut db).unwrap();
    assert!(settle(&tx, &space, &laptop, &MoveTicket::generate()).unwrap());
}

#[test]
fn a_move_settles_as_kept_while_its_destination_reported_the_space_moved_away() {
    use shoal_protocol::space_state::{SpaceSnapshot, SpaceState};
    use shoal_protocol::transfer::MovePhase;
    let mut db = crate::test_support::with_machines(&["desk", "laptop"]);
    let (space, laptop) = ids();
    let snapshot = SpaceSnapshot {
        moving: Some(MovePhase::Delivered),
        ..SpaceSnapshot::chat()
    };
    let mut moved_away: SpaceSummary = serde_json::from_value(json!({
        "id": "a", "number": 1, "name": "moving", "kind": "chat", "parent": shoal_ids::space_ids::SpaceId::ROOT, "status": "working",
    }))
    .unwrap();
    moved_away.space_state = Some(SpaceState::of(&snapshot));
    let tx = crate::test_support::write(&mut db).unwrap();
    records::apply(&tx, &laptop, Report::Whole(vec![moved_away])).unwrap();
    assert_eq!(records::owner(&tx.state(), &space), Some(laptop.clone()));
    assert!(!settle(&tx, &space, &laptop, &MoveTicket::generate()).unwrap());
}

#[test]
fn each_space_a_ticket_carries_settles_by_its_own_claim() {
    let mut db = database();
    let (parent, laptop) = ids();
    let child: SpaceId = "b".to_owned().into();
    let ticket = MoveTicket::generate();
    let tx = crate::test_support::write(&mut db).unwrap();
    record_claim(&tx, &laptop, &parent, &ticket).unwrap();

    assert!(settle(&tx, &parent, &laptop, &ticket).unwrap());
    assert!(!settle(&tx, &child, &laptop, &ticket).unwrap());
    assert!(record_claim(&tx, &laptop, &child, &ticket).is_err());
}

#[test]
fn a_claim_forgets_the_outcomes_older_than_they_are_kept() {
    let (space, laptop) = ids();
    let mut db = database();
    let (old, new) = (MoveTicket::generate(), MoveTicket::generate());
    let tx = crate::test_support::write(&mut db).unwrap();
    record_claim(&tx, &laptop, &space, &old).unwrap();
    let aged = UnixTime::now() - KEPT - Duration::from_secs(60);
    let state = tx.state();
    for operation in shoal_store::operation_kinds::all::<MachineOperations>(&state) {
        let aged = operation.begun_at(aged);
        tx.put(&crate::operations::MachineOperationWriter::new(), aged);
    }

    record_claim(&tx, &laptop, &space, &new).unwrap();

    assert_eq!(outcome(&tx.state(), &laptop, &space, &old).unwrap(), None);
    let claimed = Some(TicketOutcome::Claimed);
    assert_eq!(
        outcome(&tx.state(), &laptop, &space, &new).unwrap(),
        claimed
    );
}
