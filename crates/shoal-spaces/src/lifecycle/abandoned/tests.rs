use crate::lifecycle::Removal;
use crate::lifecycle::tests::{fixture, fixture_supplying, removal_entries};
use crate::model::EventCause;
use crate::stand_in::{execution_records, lease_records};
use crate::state::WorkspaceState::{Stopping, Updating};
use crate::workspace::lifecycle::{Hold, finish, hold};
use crate::{
    events::EventKind,
    removal::{InspectionPolicy, NOTHING},
    state::WorkspaceState,
    workspace::reservation::RemovalRules,
};
use rusqlite::Connection;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;
use shoal_store::lifecycle::Reservation;
use shoal_store::test_support::lifecycles::kept;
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
        .reserve_lifecycle_for_removal(&workspace, RemovalRules::default())
        .await
        .unwrap();
    (crate::events::record_removal_start(&manager.store, &workspace.id, EventCause::Idle))
        .await
        .unwrap();
    manager.spaces.interrupted_operations().await.unwrap();

    let failed = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(failed.state, WorkspaceState::Failed);
    let hint = format!("shoal rm {}", Selector::from(workspace.number));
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
            .reserve_space(&*manager, &workspace.id, removal)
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
    let hint = format!("shoal rm {}", Selector::from(workspace.number));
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
    assert_failed_once_released(&manager, &workspace.id).await;
}

#[tokio::test]
async fn an_operation_whose_finish_rolls_back_fails_its_workspace() {
    let (manager, workspace) = fixture().await;
    let reservation = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Updating)
        .await
        .unwrap();
    // The finish's transaction fails after its move, and drops the
    // reservation on the store's thread, outside the runtime.
    let finished = manager.store.write(move |tx| -> anyhow::Result<()> {
        finish(tx, &reservation, WorkspaceState::Ready, None)?;
        anyhow::bail!("a later write of the finish failed")
    });
    finished.await.unwrap_err();
    assert_failed_once_released(&manager, &workspace.id).await;
}

#[tokio::test]
async fn a_hold_that_rolled_back_leaves_the_hold_queued_before_its_end() {
    let (manager, workspace) = fixture().await;
    let store = manager.store.clone();
    let worktree = workspace.repository.worktree.id.clone();
    let (first, next) = (manager.spaces.abandoned(), manager.spaces.abandoned());
    let (send, receive) = std::sync::mpsc::channel();
    // The next hold queues while the first one's transaction runs, so it
    // runs before anything the first one's end queues, and takes the
    // generation its rollback gives back.
    let rolled_back = manager.store.write(move |tx| -> anyhow::Result<()> {
        let held = hold(tx, &worktree, &[WorkspaceState::Ready], Updating, first)?;
        assert!(matches!(held, Hold::Held(_)), "{held:?}");
        send.send(store.try_queue_write(move |tx| {
            hold(tx, &worktree, &[WorkspaceState::Ready], Updating, next)
        }))
        .unwrap();
        anyhow::bail!("the first hold's commit failed")
    });
    rolled_back.await.unwrap_err();
    let next = receive.recv().unwrap().expect("the store's queue had room");
    let Hold::Held(_next) = next.await.unwrap() else {
        panic!("the next hold found the workspace held");
    };
    // Whatever the first hold's end queued has run once this write has.
    manager.store.write(|_| Ok(())).await.unwrap();

    let current = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(current.state, Updating);
}

/// Wait, as a command's start does, for the workspace `id` to leave the
/// update a dropped reservation held, and check that it failed.
async fn assert_failed_once_released(manager: &crate::stand_in::Fixture, id: &SpaceId) {
    let ended = manager.spaces.await_reservation_end(id, || Ok(()));
    tokio::time::timeout(std::time::Duration::from_secs(60), ended)
        .await
        .unwrap()
        .unwrap();

    let failed = manager.spaces.workspace_by_id(id).await.unwrap();
    assert_eq!(failed.state, WorkspaceState::Failed);
    let error = failed.repository.worktree.error.unwrap();
    assert!(error.contains("updating ended early"), "{error}");
}

/// A workspace held in `Stopping` for a test of what an operation that
/// ended early leaves.
fn stopping() -> (Connection, SpaceId, Reservation) {
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let workspace = seeds::ready_workspace(&tx, "repo", "work", "fix").unwrap();
    let held = hold(
        &tx,
        &worktree(&tx, &workspace.id),
        &[WorkspaceState::Ready],
        Stopping,
        kept(),
    );
    let Hold::Held(reservation) = held.unwrap() else {
        panic!("the seed was not held");
    };
    tx.commit().unwrap();
    (db, workspace.id, reservation)
}

fn worktree(tx: &shoal_store::Write<'_>, id: &SpaceId) -> shoal_ids::worktree_ids::WorktreeId {
    shoal_store::spaces::worktree_of(&tx.state(), id).unwrap()
}

fn state(tx: &shoal_store::Write<'_>, id: &SpaceId) -> WorkspaceState {
    shoal_store::spaces::workspace_state(&tx.state(), id).unwrap()
}

#[test]
fn an_operation_that_ended_early_leaves_a_workspace_another_path_moved_on() {
    let (mut db, id, reservation) = stopping();
    let tx = write(&mut db).unwrap();
    finish(&tx, &reservation, WorkspaceState::Ready, None).unwrap();
    let generation = reservation.generation();
    super::fail_abandoned(&tx, &worktree(&tx, &id), Stopping, generation).unwrap();
    assert_eq!(state(&tx, &id), WorkspaceState::Ready);
}

#[test]
fn an_operation_that_ended_early_leaves_the_hold_of_the_next() {
    let (mut db, id, first) = stopping();
    let tx = write(&mut db).unwrap();
    finish(&tx, &first, WorkspaceState::Ready, None).unwrap();
    let next = hold(
        &tx,
        &worktree(&tx, &id),
        &[WorkspaceState::Ready],
        Stopping,
        kept(),
    )
    .unwrap();
    assert!(matches!(next, Hold::Held(_)), "{next:?}");

    super::fail_abandoned(&tx, &worktree(&tx, &id), Stopping, first.generation()).unwrap();
    assert_eq!(state(&tx, &id), Stopping);
}

#[tokio::test(start_paused = true)]
async fn a_failure_the_store_refused_is_written_again_until_stored() {
    let attempts = std::sync::atomic::AtomicUsize::new(0);
    let stored = super::retried(
        || false,
        || async {
            let attempt = attempts.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            anyhow::ensure!(attempt >= 2, "the disk is full");
            Ok(())
        },
    );
    assert!(stored.await);
    assert_eq!(attempts.into_inner(), 3);
}

#[tokio::test(start_paused = true)]
async fn a_store_that_shut_down_leaves_the_failure_to_startup() {
    let stored = super::retried(|| true, || async { anyhow::bail!("unreachable") });
    assert!(!stored.await);
}

#[tokio::test]
async fn an_interrupted_removal_for_every_space_forgets_the_record_of_its_intact_worktree() {
    let (manager, workspace) = fixture_supplying(|daemon| {
        daemon.alone();
        let recorded = daemon.recorded.clone();
        daemon.execution_records = Box::new(execution_records::Uninterrupted(recorded));
        daemon.lease_records = Box::new(lease_records::Unleased);
    })
    .await;
    let worktree = workspace.repository.worktree.id.clone();
    let cause = crate::model::CheckpointCause::Removal;
    let checkpoint = (manager.spaces)
        .checkpoint(&*manager, &workspace, cause, None)
        .await
        .unwrap();
    let kept = *crate::restore::records::kept_worktree(&workspace.repository.worktree, checkpoint);
    // A removal for every space kept its record, and the daemon stopped
    // before Git deleted the worktree.
    let _held = manager
        .spaces
        .reserve_lifecycle_for_removal(&workspace, RemovalRules::default())
        .await
        .unwrap();
    (manager.store)
        .write(move |tx| {
            crate::worktree_removals::records::keep(tx, &kept, None);
            Ok(())
        })
        .await
        .unwrap();

    manager.spaces.interrupted_operations().await.unwrap();

    let state = manager.store.state();
    assert!(crate::worktree_removals::records::read(&state, &worktree).is_none());
}
