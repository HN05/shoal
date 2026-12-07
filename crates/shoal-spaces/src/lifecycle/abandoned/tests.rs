use crate::lifecycle::Removal;
use crate::lifecycle::tests::{fixture, fixture_supplying, removal_entries};
use crate::model::EventCause;
use crate::stand_in::{execution_records, lease_records};
use crate::{
    events::EventKind,
    removal::{InspectionPolicy, NOTHING},
    state::WorkspaceState,
    workspace::reservation::RemovalRules,
};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::{migrated_with, seeds, write};

#[tokio::test]
async fn a_removal_the_daemon_stopped_fails_its_workspace_for_shoal_rm() {
    let (manager, workspace) = fixture_supplying(|daemon| {
        daemon.alone();
        let recorded = daemon.recorded.clone();
        daemon.execution_records = Box::new(execution_records::Uninterrupted(recorded));
        daemon.lease_records = Box::new(lease_records::Unleased);
    })
    .await;
    let selector = SpaceSelector::id(&workspace.id);
    // A removal reserved it, and the daemon stopped before it finished.
    let _held = manager
        .spaces
        .reserve_lifecycle_for_removal(&workspace.id, RemovalRules::default())
        .await
        .unwrap();
    (crate::events::record_removal_start(&manager.store, &workspace.id, EventCause::Idle))
        .await
        .unwrap();
    manager.spaces.interrupted_operations().await.unwrap();

    let failed = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(failed.state, WorkspaceState::Failed);
    let hint = format!("shoal rm {}", workspace.number);
    let error = failed.repository.worktree.error.unwrap();
    assert!(error.contains(&hint), "{error}");
    assert_eq!(
        removal_entries(&manager, &selector).await,
        [
            (EventKind::RemovalStarted, Some(EventCause::Idle)),
            (EventKind::Retained, Some(EventCause::Idle)),
        ]
    );

    manager
        .spaces
        .remove_selected(
            &*manager,
            &selector,
            NOTHING.clone(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(manager.spaces.workspace_by_id(&workspace.id).await.is_err());
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn a_removal_whose_work_ends_early_fails_its_workspace() {
    let (manager, workspace) = fixture().await;
    let selector = SpaceSelector::id(&workspace.id);
    let removal = Removal::Manual {
        unsaved: &NOTHING,
        inspection: InspectionPolicy::GitOnly,
        release_holds: true,
        taking: None,
        for_repository: false,
        moved: None,
        lives_on: false,
    };
    // Its work ends, as a panic ends it, before it removes or retains it.
    drop(
        manager
            .spaces
            .reserve_space(&workspace.id, removal)
            .await
            .unwrap(),
    );
    let failed = tokio::time::timeout(std::time::Duration::from_secs(60), async {
        loop {
            let current = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
            if current.state != WorkspaceState::Removing {
                return current;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
        }
    })
    .await
    .unwrap();

    assert_eq!(failed.state, WorkspaceState::Failed);
    let hint = format!("shoal rm {}", workspace.number);
    let error = failed.repository.worktree.error.unwrap();
    assert!(error.contains(&hint), "{error}");
    // It ended before it began its work, which records the start.
    assert_eq!(
        removal_entries(&manager, &selector).await,
        [(EventKind::Retained, Some(EventCause::Manual))]
    );
}

#[tokio::test]
async fn an_operation_whose_work_ends_early_fails_its_workspace() {
    let (manager, workspace) = fixture().await;
    // Its work ends, as a panic ends it, before it moves the workspace on.
    drop(
        manager
            .spaces
            .reserve_lifecycle(&workspace.id, WorkspaceState::Updating)
            .await
            .unwrap(),
    );
    // A command's start waits out the update.
    let ended = manager
        .spaces
        .await_reservation_end(&workspace.id, || Ok(()));
    tokio::time::timeout(std::time::Duration::from_secs(60), ended)
        .await
        .unwrap()
        .unwrap();

    let failed = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(failed.state, WorkspaceState::Failed);
    let error = failed.repository.worktree.error.unwrap();
    assert!(error.contains("updating ended early"), "{error}");
}

#[test]
fn an_operation_that_ended_early_leaves_a_workspace_another_path_moved_on() {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let workspace = seeds::ready_workspace(&db, "repo", "work", "fix").unwrap();
    let tx = write(&mut db).unwrap();
    // The seed is ready, where another path moved it on.
    super::fail_abandoned(&tx, &workspace.id, WorkspaceState::Stopping).unwrap();

    let state: WorkspaceState = tx
        .query_row(
            "SELECT state FROM workspaces WHERE id=?1",
            [&workspace.id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(state, WorkspaceState::Ready);
}
