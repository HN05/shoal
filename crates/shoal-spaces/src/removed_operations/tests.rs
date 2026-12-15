use super::*;
use shoal_protocol::time::UnixTime;
use shoal_store::test_support::write_with;

fn store() -> rusqlite::Connection {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    shoal_store::test_support::seeds::removal_record(&tx, &id(), None);
    tx.commit().unwrap();
    db
}

fn id() -> SpaceId {
    "s".to_owned().into()
}

/// A move of the record to the machine named `machine`, carrying `ticket`.
fn to(ticket: &MoveTicket, machine: &str) -> RecordMove {
    RecordMove {
        ticket: ticket.clone(),
        machine: machine.to_owned(),
        member: format!("id-{machine}").into(),
    }
}

#[test]
fn a_record_move_settles_once() {
    let mut db = store();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let ticket = "t".to_owned().into();
    delivering(&tx, &id(), &to(&ticket, "laptop"));
    settling(&tx, &id(), &ticket).unwrap();
    // A second settle finds it settling already.
    settling(&tx, &id(), &ticket).unwrap();
    let [pending] = of_record(&tx.state(), &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Move(RecordMoveState::Settling));
}

#[test]
fn a_finished_import_leaves_its_record() {
    let mut db = store();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    claiming(&tx, &id(), &"t".to_owned().into());
    let [pending] = of_record(&tx.state(), &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Import(ImportState::Claiming));
    finish(&tx, &id()).unwrap();
    assert_eq!(of_record(&tx.state(), &id()).unwrap(), Vec::new());
    assert!(shoal_store::removed_spaces::is_removed(&tx.state(), &id()));
}

#[test]
fn a_record_move_that_ends_leaves_an_earlier_one_settling() {
    let mut db = store();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (earlier, later) = ("earlier".to_owned().into(), "later".to_owned().into());
    delivering(&tx, &id(), &to(&earlier, "laptop"));
    settling(&tx, &id(), &earlier).unwrap();
    delivering(&tx, &id(), &to(&later, "desk"));

    finish_move(&tx, &id(), &later).unwrap();

    let [pending] = of_record(&tx.state(), &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Move(RecordMoveState::Settling));
}

#[test]
fn a_record_is_moved_by_its_pending_ticket_alone() {
    let mut db = store();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (earlier, later) = ("earlier".to_owned().into(), "later".to_owned().into());
    delivering(&tx, &id(), &to(&earlier, "laptop"));
    assert!(moves(&tx.state(), &id(), &earlier).unwrap());
    // As the record came back here, which forgot the earlier move.
    finish(&tx, &id()).unwrap();
    claiming(&tx, &id(), &later);
    assert!(!moves(&tx.state(), &id(), &earlier).unwrap());
}

#[test]
fn a_claimed_import_ends_only_its_own_operation() {
    let mut db = store();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let (imported, onward) = ("imported".to_owned().into(), "onward".to_owned().into());
    claiming(&tx, &id(), &imported);
    // As a move of the record onward that started meanwhile.
    delivering(&tx, &id(), &to(&onward, "desk"));

    finish_import(&tx, &id(), &imported).unwrap();

    let [pending] = of_record(&tx.state(), &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Move(RecordMoveState::Delivering));
}

/// Operations as their records keep them: an import's, a move's as it
/// delivers and one a claim of this run carries out as it settles.
pub(super) fn operations() -> Vec<RemovedOperationRecord> {
    let at = UnixTime::from_seconds(1);
    let import = RemovedOperation::Import(Import {
        ticket: "ticket-0".to_owned().into(),
    });
    let moved = |ticket: &str| {
        RemovedOperation::Move(RecordMove {
            ticket: ticket.to_owned().into(),
            machine: "laptop".to_owned(),
            member: MemberId::from("machine-1"),
        })
    };
    let (import_kind, move_kind) = (RemovedOperationKind::Import, RemovedOperationKind::Move);
    let (first, second): (SpaceId, SpaceId) = ("space-0".into(), "space-1".into());
    vec![
        StoredOperation::new(1, first, import_kind, ImportState::Claiming, import, at),
        StoredOperation::new(
            2,
            second.clone(),
            move_kind,
            RecordMoveState::Delivering,
            moved("ticket-1"),
            at,
        ),
        StoredOperation::new(
            3,
            second,
            move_kind,
            RecordMoveState::Settling,
            moved("ticket-2"),
            at,
        )
        .claimed_by(7),
    ]
}

#[test]
fn completion_stays_hidden_while_a_lost_reply_leaves_ownership_unsettled() {
    let mut db = store();
    let tx = write_with(&mut db, crate::migrations::TESTED).unwrap();
    let ticket = MoveTicket::generate();
    crate::restore::records::set_completion(&tx, &id(), true);
    delivering(&tx, &id(), &to(&ticket, "laptop"));
    assert!(!settled(&tx.state(), &id()));
    settling(&tx, &id(), &ticket).unwrap();
    assert!(!settled(&tx.state(), &id()));
    crate::restore::records::forget(&tx, &id()).unwrap();
    assert!(!shoal_store::removed_spaces::completed(&tx.state(), &id()));
}
