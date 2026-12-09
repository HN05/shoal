use rusqlite::Connection;
use shoal_store::test_support::{lifecycles::put_workspace, migrated_with, seeds, write};

use super::*;
use crate::state::WorkspaceState;

/// The workspace `work`, which a removal took from `before`.
fn removing(db: &mut Connection, before: WorkspaceState) -> SpaceId {
    let tx = write(db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    put_workspace(&tx, &id, before).unwrap();
    put_workspace(&tx, &id, WorkspaceState::Removing).unwrap();
    tx.commit().unwrap();
    id
}

fn recorded(db: &Connection, id: &SpaceId) -> (WorkspaceState, Option<String>, bool) {
    let row = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
    let query = "SELECT state,setup_finished FROM workspaces WHERE id=?1";
    let (state, setup_finished) = db.query_row(query, [id], row).unwrap();
    let stored = shoal_store::workspace_records::stored(db, id)
        .unwrap()
        .unwrap();
    (state, stored.error, setup_finished)
}

#[test]
fn a_setup_reserves_no_workspace_a_removal_holds() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = removing(&mut db, Ready);
    let tx = write(&mut db).unwrap();
    assert!(!reserve(&tx, &id).unwrap());
    assert_eq!(recorded(&tx, &id).0, WorkspaceState::Removing);
}

#[test]
fn a_setup_that_ends_leaves_a_workspace_a_removal_took() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = removing(&mut db, Preparing);
    let tx = write(&mut db).unwrap();
    end(&tx, &id, None).unwrap();
    assert_eq!(recorded(&tx, &id), (WorkspaceState::Removing, None, false));
}

#[test]
fn a_failed_setup_records_its_error_with_the_failure() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    assert!(reserve(&tx, &id).unwrap());
    end(&tx, &id, Some("exit 1")).unwrap();
    let failed = (WorkspaceState::Failed, Some("exit 1".into()), false);
    assert_eq!(recorded(&tx, &id), failed);
}
