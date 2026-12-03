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

#[test]
fn a_record_move_settles_once_and_goes_with_its_record() {
    let mut db = store();
    let tx = write(&mut db).unwrap();
    delivering(&tx, &id(), &"t".to_owned().into(), "laptop").unwrap();
    settling(&tx, &id()).unwrap();
    // A second settle finds it settling already.
    settling(&tx, &id()).unwrap();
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
