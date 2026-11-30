use rusqlite::Connection;
use shoal_store::test_support::{lifecycles::put_workspace, migrated, seeds, write};

use super::*;

/// The workspace `work` of the repository `repo`, in `state` with `error`.
fn workspace(db: &mut Connection, state: WorkspaceState, error: &str) -> SpaceId {
    let id = seeds::ready_workspace(db, "repo", "work", "fix")
        .unwrap()
        .id;
    let tx = write(db).unwrap();
    put_workspace(&tx, &id, state).unwrap();
    tx.execute("UPDATE workspaces SET error=?2 WHERE id=?1", (&id, error))
        .unwrap();
    tx.commit().unwrap();
    id
}

fn recorded(db: &Connection, id: &SpaceId) -> (WorkspaceState, Option<String>) {
    let row = |row: &rusqlite::Row<'_>| Ok((row.get(0)?, row.get(1)?));
    (db.query_row("SELECT state,error FROM workspaces WHERE id=?1", [id], row)).unwrap()
}

#[test]
fn a_moved_workspace_the_restart_quarantined_is_ready_again_without_its_error() {
    let mut db = migrated().unwrap();
    let id = workspace(&mut db, Failed, "daemon stopped during workspace operation");
    let tx = write(&mut db).unwrap();
    restore_moved(&tx, &id, Ready).unwrap();
    assert_eq!(recorded(&tx, &id), (Ready, None));
}

#[test]
fn a_moved_workspace_another_operation_took_stays_with_it() {
    let mut db = migrated().unwrap();
    let id = workspace(&mut db, Reconciling, "");
    let tx = write(&mut db).unwrap();
    put_workspace(&tx, &id, Ready).unwrap();
    put_workspace(&tx, &id, WorkspaceState::Updating).unwrap();
    restore_moved(&tx, &id, Ready).unwrap();
    assert_eq!(recorded(&tx, &id).0, WorkspaceState::Updating);
}

#[test]
fn a_repository_moves_none_of_its_workspaces_while_one_is_held() {
    let mut db = migrated().unwrap();
    let id = workspace(&mut db, WorkspaceState::Stopping, "");
    let tx = write(&mut db).unwrap();
    let error = reconcile_moving(&tx, &"repo".into()).unwrap_err();
    assert!(error.to_string().contains("stopping"), "{error:#}");
    assert_eq!(recorded(&tx, &id).0, WorkspaceState::Stopping);
}

#[test]
fn a_failed_workspace_keeps_its_error_through_its_repository_s_move() {
    let mut db = migrated().unwrap();
    let id = workspace(&mut db, Failed, "setup failed (exit 1)");
    let tx = write(&mut db).unwrap();
    reconcile_moving(&tx, &"repo".into()).unwrap();
    let failure = Some("setup failed (exit 1)".to_owned());
    assert_eq!(recorded(&tx, &id), (Reconciling, failure.clone()));
    restore_moved(&tx, &id, Failed).unwrap();
    assert_eq!(recorded(&tx, &id), (Failed, failure));
}
