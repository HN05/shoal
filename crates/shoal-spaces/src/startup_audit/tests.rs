use crate::stand_in::Fixture;
use crate::startup_audit::*;
use crate::state::WorkspaceState;
use anyhow::Result;
use shoal_core::test_support::repository;

use shoal_ids::space_ids::SpaceId;

#[tokio::test]
async fn recheck_readies_only_workspaces_the_audit_failed_once_they_verify() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut workspaces = Vec::new();
    for name in ["mounted", "setup", "missing"] {
        workspaces.push(
            manager
                .create_workspace(&repo.id, name.into(), None, None, None)
                .await
                .unwrap(),
        );
    }
    let failure = format!("{STARTUP_OWNERSHIP_FAILURE}: worktree was not there");
    for (workspace, error) in [
        (&workspaces[0], failure.clone()),
        (&workspaces[1], "setup failed (exit 1)".to_owned()),
        (&workspaces[2], failure.clone()),
    ] {
        manager
            .spaces
            .set_state(&workspace.id, WorkspaceState::Failed, Some(error))
            .await
            .unwrap();
    }
    // Its worktree is still gone, so its ownership cannot verify.
    std::fs::remove_dir_all(&workspaces[2].path).unwrap();

    manager
        .spaces
        .recheck_startup_failures(&*manager)
        .await
        .unwrap();

    let state = |id: SpaceId| {
        let manager = manager.daemon.clone();
        async move { manager.spaces.workspace_by_id(&id).await.unwrap() }
    };
    let mounted = state(workspaces[0].id.clone()).await;
    assert_eq!(mounted.state, WorkspaceState::Ready);
    assert_eq!(mounted.error, None);
    let setup = state(workspaces[1].id.clone()).await;
    assert_eq!(setup.state, WorkspaceState::Failed);
    assert_eq!(setup.error.as_deref(), Some("setup failed (exit 1)"));
    let missing = state(workspaces[2].id.clone()).await;
    assert_eq!(missing.state, WorkspaceState::Failed);
    assert_eq!(missing.error, Some(failure));
}

#[tokio::test]
async fn the_audit_fails_workspaces_whose_file_access_stalls_until_a_recheck_finishes() {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "stalled".into(), None, None, None)
        .await
        .unwrap();
    // Paused only around the stall, since real Git would let the clock
    // run out its time limit.
    tokio::time::pause();
    let stalled = manager
        .spaces
        .file_access
        .checked(
            &manager.spaces.notifications,
            &workspace.path,
            std::future::pending::<Result<()>>(),
        )
        .await;
    tokio::time::resume();
    assert!(stalled.is_err());

    manager.spaces.audit_worktrees(&*manager).await.unwrap();
    let audited = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(audited.state, WorkspaceState::Failed);
    let error = audited.repository.worktree.error.unwrap();
    assert!(error.starts_with(STARTUP_OWNERSHIP_FAILURE), "{error}");

    // The recheck skips the directory until it is due to check it again.
    manager
        .spaces
        .recheck_startup_failures(&*manager)
        .await
        .unwrap();
    let skipped = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(skipped.state, WorkspaceState::Failed);
    tokio::time::pause();
    tokio::time::advance(crate::file_access::RECHECK_AFTER).await;
    tokio::time::resume();
    manager
        .spaces
        .recheck_startup_failures(&*manager)
        .await
        .unwrap();
    let ready = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(ready.state, WorkspaceState::Ready);
    assert_eq!(manager.spaces.file_access.stalls(), []);
}

#[tokio::test]
async fn the_audit_leaves_a_workspace_an_operation_took_since_it_was_listed() {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let listed = manager
        .create_workspace(&repo.id, "updating".into(), None, None, None)
        .await
        .unwrap();
    let updating = WorkspaceState::Updating;
    (manager.spaces.set_state(&listed.id, updating, None))
        .await
        .unwrap();
    let error = format!("{STARTUP_OWNERSHIP_FAILURE}: worktree was not there");
    let quarantined = manager.spaces.quarantine_unowned(&listed, error);
    quarantined.await.unwrap();
    let taken = manager.spaces.workspace_by_id(&listed.id).await.unwrap();
    assert_eq!((taken.state, taken.error.clone()), (updating, None));
}
