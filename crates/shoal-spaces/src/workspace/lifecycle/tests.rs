use rusqlite::Connection;
use shoal_store::test_support::lifecycles::{kept, put_workspace};
use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;
use crate::state::WorkspaceState::{Failed, Preparing, Ready, Removing, Stopping};

/// A database holding the workspace `work` in `state`.
fn database(state: WorkspaceState) -> (Connection, SpaceId) {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let workspace = seeds::ready_workspace(&tx, "repo", "work", "fix").unwrap();
    put_workspace(&tx, &workspace.id, state).unwrap();
    tx.commit().unwrap();
    (db, workspace.id)
}

fn recorded(db: &Connection, id: &SpaceId) -> (WorkspaceState, Option<String>) {
    let state = db.query_row("SELECT state FROM workspaces WHERE id=?1", [id], |row| {
        row.get(0)
    });
    let stored = shoal_store::workspace_records::stored(db, id)
        .unwrap()
        .unwrap();
    (state.unwrap(), stored.error)
}

fn held(hold: Hold) -> Reservation {
    match hold {
        Hold::Held(reservation) => reservation,
        other => panic!("the workspace was not held: {other:?}"),
    }
}

#[test]
fn a_held_workspace_keeps_the_state_it_had_for_its_finish() {
    let (mut db, id) = database(Failed);
    let tx = write(&mut db).unwrap();
    let reservation = held(hold(&tx, &id, &[Ready, Failed], Stopping, kept()).unwrap());
    assert_eq!(reservation.previous(), Failed);
    assert_eq!(recorded(&tx, &id).0, Stopping);
    finish(&tx, &reservation, Failed, Some("stop failed")).unwrap();
    assert_eq!(recorded(&tx, &id), (Failed, Some("stop failed".into())));
}

#[test]
fn a_workspace_in_another_state_is_not_held() {
    let (mut db, id) = database(Removing);
    let tx = write(&mut db).unwrap();
    let hold = hold(&tx, &id, &[Ready, Failed], Stopping, kept()).unwrap();
    assert!(matches!(hold, Hold::Stale(Removing)), "{hold:?}");
    assert_eq!(recorded(&tx, &id).0, Removing);
}

#[test]
fn finishing_refuses_a_workspace_another_operation_moved_elsewhere() {
    let (mut db, id) = database(Ready);
    let tx = write(&mut db).unwrap();
    let reservation = held(hold(&tx, &id, &[Ready], Stopping, kept()).unwrap());
    put_workspace(&tx, &id, Failed).unwrap();
    let error = finish(&tx, &reservation, Ready, None).unwrap_err();
    assert!(
        error.to_string().contains("workspace is failed"),
        "{error:#}"
    );
    assert_eq!(recorded(&tx, &id).0, Failed);
}

#[test]
fn finishing_accepts_a_workspace_another_operation_moved_where_it_goes() {
    let (mut db, id) = database(Ready);
    let tx = write(&mut db).unwrap();
    let reservation = held(hold(&tx, &id, &[Ready], Stopping, kept()).unwrap());
    put_workspace(&tx, &id, Ready).unwrap();
    finish(&tx, &reservation, Ready, None).unwrap();
    assert_eq!(recorded(&tx, &id).0, Ready);
}

#[test]
fn finishing_a_workspace_that_went_does_nothing() {
    let (mut db, id) = database(Ready);
    let tx = write(&mut db).unwrap();
    let reservation = held(hold(&tx, &id, &[Ready], Removing, kept()).unwrap());
    tx.execute("DELETE FROM workspaces WHERE id=?1", [&id])
        .unwrap();
    finish(&tx, &reservation, Ready, None).unwrap();
}

#[test]
fn a_stale_move_keeps_the_error_the_workspace_had() {
    let (mut db, id) = database(Ready);
    let tx = write(&mut db).unwrap();
    let moved = move_to(&tx, &id, &[Preparing], Failed, Some("setup failed")).unwrap();
    assert_eq!(moved, Transition::Stale(Ready));
    assert_eq!(recorded(&tx, &id), (Ready, None));
}

#[test]
fn a_move_counts_a_change_of_state_in_the_record_it_writes() {
    let stored = StoredWorkspace {
        lifecycle_generation: 4,
        ..Default::default()
    };
    let failed = moved(stored.clone(), Preparing, Failed, |stored| {
        stored.error = Some("setup exited 1".into());
    });
    assert_eq!(
        (failed.lifecycle_generation, failed.error.as_deref()),
        (5, Some("setup exited 1"))
    );
    let kept = moved(stored, Ready, Ready, |_| {});
    assert_eq!(kept.lifecycle_generation, 4);
}

#[test]
fn the_workspace_record_moves_as_the_state_column_does() {
    use shoal_store::kinds::Kind;
    use shoal_store::transitions::LifecycleColumn;
    let column: std::collections::BTreeSet<_> = (WorkspaceLifecycle::MOVES.iter())
        .map(|(from, to)| (from.as_str(), to.as_str()))
        .collect();
    let lifecycle = shoal_store::workspace_records::WorkspaceKind::LIFECYCLE.unwrap();
    let record = lifecycle.moves.iter().copied().collect();
    assert_eq!(column, record);
}
