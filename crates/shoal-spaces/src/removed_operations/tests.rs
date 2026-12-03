use super::*;
use shoal_store::test_support::write;

fn store() -> rusqlite::Connection {
    let db = shoal_store::test_support::migrated_with(crate::migrations::TESTED).unwrap();
    db.execute(
        "INSERT INTO removed_spaces(space_id,chat,expires_at,record) VALUES ('s',1,4102444800,'{}')",
        [],
    )
    .unwrap();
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
fn a_record_move_settles_once_and_goes_with_its_record() {
    let mut db = store();
    let tx = write(&mut db).unwrap();
    let ticket = "t".to_owned().into();
    delivering(&tx, &id(), &to(&ticket, "laptop")).unwrap();
    settling(&tx, &id(), &ticket).unwrap();
    // A second settle finds it settling already.
    settling(&tx, &id(), &ticket).unwrap();
    let [pending] = of_record(&tx, &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Move(RecordMoveState::Settling));
    tx.execute("DELETE FROM removed_spaces WHERE space_id='s'", [])
        .unwrap();
    assert_eq!(of_record(&tx, &id()).unwrap(), Vec::new());
}

#[test]
fn a_finished_import_leaves_its_record() {
    let mut db = store();
    let tx = write(&mut db).unwrap();
    claiming(&tx, &id(), &"t".to_owned().into()).unwrap();
    let [pending] = of_record(&tx, &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Import(ImportState::Claiming));
    finish(&tx, &id()).unwrap();
    assert_eq!(of_record(&tx, &id()).unwrap(), Vec::new());
    assert!(crate::restore::records::kept(&tx, &id()).unwrap());
}

#[test]
fn a_record_move_that_ends_leaves_an_earlier_one_settling() {
    let mut db = store();
    let tx = write(&mut db).unwrap();
    let (earlier, later) = ("earlier".to_owned().into(), "later".to_owned().into());
    delivering(&tx, &id(), &to(&earlier, "laptop")).unwrap();
    settling(&tx, &id(), &earlier).unwrap();
    delivering(&tx, &id(), &to(&later, "desk")).unwrap();

    finish_move(&tx, &id(), &later).unwrap();

    let [pending] = of_record(&tx, &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Move(RecordMoveState::Settling));
}

#[test]
fn a_record_is_moved_by_its_pending_ticket_alone() {
    let mut db = store();
    let tx = write(&mut db).unwrap();
    let (earlier, later) = ("earlier".to_owned().into(), "later".to_owned().into());
    delivering(&tx, &id(), &to(&earlier, "laptop")).unwrap();
    assert!(moves(&tx, &id(), &earlier).unwrap());
    // As the record came back here, which forgot the earlier move.
    finish(&tx, &id()).unwrap();
    claiming(&tx, &id(), &later).unwrap();
    assert!(!moves(&tx, &id(), &earlier).unwrap());
}

#[test]
fn a_claimed_import_ends_only_its_own_operation() {
    let mut db = store();
    let tx = write(&mut db).unwrap();
    let (imported, onward) = ("imported".to_owned().into(), "onward".to_owned().into());
    claiming(&tx, &id(), &imported).unwrap();
    // As a move of the record onward that started meanwhile.
    delivering(&tx, &id(), &to(&onward, "desk")).unwrap();

    finish_import(&tx, &id(), &imported).unwrap();

    let [pending] = of_record(&tx, &id()).unwrap().try_into().unwrap();
    assert_eq!(pending.step, Step::Move(RecordMoveState::Delivering));
}
