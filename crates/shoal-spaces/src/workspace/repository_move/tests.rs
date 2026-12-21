use rusqlite::Connection;
use shoal_store::test_support::lifecycles::{put_workspace, put_workspace_with};
use shoal_store::test_support::{migrated_with, seeds, write};

use super::*;

fn workspace(db: &mut Connection, state: WorkspaceState, error: Option<&str>) -> SpaceId {
    let tx = write(db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    put_workspace_with(&tx, &id, state, error).unwrap();
    tx.commit().unwrap();
    id
}

fn recorded(tx: &shoal_store::Write<'_>, id: &SpaceId) -> (WorkspaceState, Option<String>) {
    let workspace = shoal_store::spaces::workspace_row(&tx.state(), id)
        .cloned()
        .unwrap();
    (workspace.state, workspace.record.error)
}

#[test]
fn a_moved_workspace_the_restart_quarantined_is_ready_again_without_its_error() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let error = Some("daemon stopped during workspace operation");
    let id = workspace(&mut db, Failed, error);
    let tx = write(&mut db).unwrap();
    restore(&tx, &id, Ready).unwrap();
    assert_eq!(recorded(&tx, &id), (Ready, None));
}

#[test]
fn a_moved_workspace_another_operation_took_stays_with_it() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = workspace(&mut db, Reconciling, None);
    let tx = write(&mut db).unwrap();
    put_workspace(&tx, &id, WorkspaceState::Updating).unwrap();
    restore(&tx, &id, Ready).unwrap();
    assert_eq!(recorded(&tx, &id).0, WorkspaceState::Updating);
}

#[test]
fn a_repository_moves_none_of_its_workspaces_while_one_is_held() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = workspace(&mut db, WorkspaceState::Stopping, None);
    let tx = write(&mut db).unwrap();
    let error = reconcile(&tx, &"repo".into()).unwrap_err();
    assert!(error.to_string().contains("stopping"), "{error:#}");
    assert_eq!(recorded(&tx, &id).0, WorkspaceState::Stopping);
}

#[test]
fn a_repository_moves_none_of_its_worktrees_while_a_held_one_is_removing() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let worked = workspace(&mut db, Ready, None);
    let tx = write(&mut db).unwrap();
    let held = seeds::ready_workspace(&tx, "repo", "held", "second")
        .unwrap()
        .id;
    put_workspace(&tx, &held, WorkspaceState::Removing).unwrap();
    crate::spaces::records::work_in(&tx, &held, None);
    let error = reconcile(&tx, &"repo".into()).unwrap_err();
    assert!(error.to_string().contains("removing"), "{error:#}");
    assert_eq!(recorded(&tx, &worked).0, Ready);
}

#[test]
fn a_failed_workspace_keeps_its_error_through_its_repository_s_move() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let id = workspace(&mut db, Failed, Some("setup failed (exit 1)"));
    let tx = write(&mut db).unwrap();
    reconcile(&tx, &"repo".into()).unwrap();
    let failure = Some("setup failed (exit 1)".to_owned());
    assert_eq!(recorded(&tx, &id), (Reconciling, failure.clone()));
    restore(&tx, &id, Failed).unwrap();
    assert_eq!(recorded(&tx, &id), (Failed, failure));
}

fn worktree(db: &Write<'_>, repository: &str, id: &str, path: &str) {
    seeds::ready_workspace(db, repository, id, id).unwrap();
    crate::spaces::records::update_workspace(db, &id.into(), |row| {
        row.path = path.into();
        row.set_git_dir(Path::new(path).join(".git"));
    });
}

#[test]
fn a_rebase_moves_only_the_repository_s_paths_inside_the_moved_directory() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    worktree(&tx, "repo", "inside", "/work/inside");
    worktree(&tx, "repo", "beside", "/work/inside-not");
    worktree(&tx, "other", "foreign", "/work/inside/foreign");
    let (source, destination) = (Path::new("/work/inside"), Path::new("/moved"));
    rebase_paths(&tx, &"repo".into(), source, destination).unwrap();
    let recorded = |id: &str| -> (String, String) {
        let state = tx.state();
        let row = shoal_store::spaces::workspace_row(&state, &id.into()).unwrap();
        let git_dir = row.git_dir().unwrap().to_string_lossy().into_owned();
        (row.path.to_string_lossy().into_owned(), git_dir)
    };
    let paths = |path: &str| (path.to_owned(), format!("{path}/.git"));
    assert_eq!(
        [recorded("inside"), recorded("beside"), recorded("foreign")],
        [
            paths("/moved"),
            paths("/work/inside-not"),
            paths("/work/inside/foreign")
        ]
    );
}
