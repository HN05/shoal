use rusqlite::Connection;
use shoal_protocol::state::QueueState;

use super::*;

/// A table of operations on rows of `subjects`.
enum Tested {}

/// The record of a tested operation.
enum TestedRecord {}

impl StoredRecord for TestedRecord {
    type Value = serde_json::Value;
    const COLUMNS: &'static [(&'static str, &'static str)] = &[("tested_operations", "record")];
}

impl OperationsTable for Tested {
    const TABLE: &'static str = "tested_operations";
    type Subject = String;
    type Kind = QueueState;
    type Record = TestedRecord;
}

/// A database with the table, two subjects and the claims the table
/// references.
fn database() -> Connection {
    let db = with_subjects("id");
    db.execute_batch(crate::operations_table!("tested_operations", "subjects"))
        .unwrap();
    db
}

/// A database with core's tables, two subjects, keyed by the column `key`,
/// and a claim an operations table references.
fn with_subjects(key: &str) -> Connection {
    let db = crate::test_support::migrated().unwrap();
    db.pragma_update(None, "foreign_keys", true).unwrap();
    db.execute_batch(&format!(
        "CREATE TABLE subjects({key} TEXT PRIMARY KEY);
         INSERT INTO subjects VALUES ('a'), ('b');
         INSERT INTO claims VALUES (7);"
    ))
    .unwrap();
    db
}

fn started(tx: &Write<'_>, subject: &str, kind: QueueState) -> OperationId {
    let record = serde_json::json!({ "subject": subject });
    start::<Tested>(tx, &subject.to_owned(), kind, &"waiting", record).unwrap()
}

#[test]
fn an_operation_reads_back_as_started_among_its_subjects() {
    let mut db = database();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let first = started(&tx, "a", QueueState::Queued);
    started(&tx, "b", QueueState::Queued);
    let of_a = of_subject::<Tested>(&tx, &"a".to_owned()).unwrap();
    let ids: Vec<OperationId> = of_a.iter().map(|operation| operation.id).collect();
    assert_eq!(ids, [first]);
    let read = get::<Tested>(&tx, first).unwrap().unwrap();
    assert_eq!(read.kind, QueueState::Queued);
    assert_eq!(read.record, serde_json::json!({ "subject": "a" }));
    assert!(!read.claimed);
    assert!(exists::<Tested>(&tx, &"a".to_owned(), QueueState::Queued).unwrap());
    assert!(!exists::<Tested>(&tx, &"a".to_owned(), QueueState::Starting).unwrap());
}

#[test]
fn a_state_its_kind_does_not_know_is_refused_when_read() {
    let mut db = database();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let id = started(&tx, "a", QueueState::Queued);
    let read = get::<Tested>(&tx, id).unwrap().unwrap();
    let error = read.state::<QueueState>().unwrap_err();
    assert!(
        format!("{error:#}").contains("unknown state waiting"),
        "{error:#}"
    );
}

#[test]
fn a_released_claim_leaves_the_operation_unclaimed() {
    let mut db = database();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let id = started(&tx, "a", QueueState::Queued);
    claim::<Tested>(&tx, id, &7).unwrap();
    assert!(get::<Tested>(&tx, id).unwrap().unwrap().claimed);
    tx.execute("DELETE FROM claims WHERE id=7", []).unwrap();
    assert!(!get::<Tested>(&tx, id).unwrap().unwrap().claimed);
}

#[test]
fn a_rewritten_record_reads_back_and_a_finished_operation_is_gone() {
    let mut db = database();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    let id = started(&tx, "a", QueueState::Queued);
    rewrite::<Tested>(&tx, id, serde_json::json!({ "held": true })).unwrap();
    let read = get::<Tested>(&tx, id).unwrap().unwrap();
    assert_eq!(read.record, serde_json::json!({ "held": true }));
    finish::<Tested>(&tx, id).unwrap();
    assert!(get::<Tested>(&tx, id).unwrap().is_none());
}

#[test]
fn an_operation_goes_with_its_subject() {
    let mut db = database();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    started(&tx, "a", QueueState::Queued);
    tx.execute("DELETE FROM subjects WHERE id='a'", []).unwrap();
    assert!(all::<Tested>(&tx).unwrap().is_empty());
}

#[test]
fn an_operation_goes_with_a_subject_named_by_its_key_column() {
    let mut db = with_subjects("space_id");
    db.execute_batch(crate::operations_table!(
        "tested_operations",
        "subjects",
        "space_id"
    ))
    .unwrap();
    let tx = crate::test_support::write_tables(&mut db).unwrap();
    started(&tx, "a", QueueState::Queued);
    tx.execute("DELETE FROM subjects WHERE space_id='a'", [])
        .unwrap();
    assert!(all::<Tested>(&tx).unwrap().is_empty());
}
