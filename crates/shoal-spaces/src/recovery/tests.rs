use crate::recovery::*;
use crate::stand_in::Fixture;
use crate::state::ExecutionState;
use crate::state::WorkspaceState;
use anyhow::Result;
use shoal_core::test_support::stalls::guard;
use shoal_core::test_support::{git, repository};
use shoal_store::test_support::seeds;

use anyhow::Context;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;

#[tokio::test]
async fn recovery_reads_only_its_executions() -> Result<()> {
    for stop in [false, true] {
        let manager = Fixture::new().await;
        let path = repository(manager.root.path(), "repo");
        let repo = manager
            .register_repository(path.to_string_lossy().into_owned().into(), None, None)
            .await?;
        let workspace = manager
            .create_workspace(&repo.id, "recovery".into(), None, None, None)
            .await?;
        let other = manager
            .create_workspace(&repo.id, "other".into(), None, None, None)
            .await?;
        let id = workspace.id.clone();
        manager
            .store
            .write(move |db| {
                seeds::bare_execution(db, "unknown", &id, ExecutionState::Unknown)?;
                seeds::bare_execution(db, "other", &other.id, ExecutionState::Running)?;
                Ok(())
            })
            .await?;
        let report = manager
            .spaces
            .reconcile(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                ReconcileOptions {
                    repair: stop,
                    stop,
                    ..Default::default()
                },
            )
            .await?;
        assert_eq!(report.directory, DirectoryState::Valid);
        assert_eq!(report.executions.len(), 1);
        let execution = report.executions.first().context("execution report")?;
        assert_eq!(execution.id, "unknown");
        assert_eq!(execution.state, ExecutionState::Unknown);
        assert!(!execution.cleared);
    }
    Ok(())
}

#[tokio::test]
async fn failed_repair_restores_the_state_it_reserved_from() -> Result<()> {
    let manager = Fixture::new().await;
    let path = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(path.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "original".into(), None, None, None)
        .await?;
    manager
        .spaces
        .record_rename_intent(&workspace.id, "new/topic")
        .await?;
    git(&workspace.path, &["branch", "-m", "unrelated"]);
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Failed, None)
        .await?;
    let repair = ReconcileOptions {
        repair: true,
        ..Default::default()
    };

    // Play the first repair: hold the gate with the lifecycle reserved while
    // the second repair reads the workspace and queues on that gate.
    let held_git = manager.gates.lock_git(workspace.repository_id()).await;
    let gate = manager.gates.git_gate(workspace.repository_id());
    let _held = manager
        .spaces
        .reserve_lifecycle(&workspace.id, WorkspaceState::Reconciling)
        .await?;
    let queued = Arc::strong_count(&gate);
    let second = {
        let manager = manager.daemon.clone();
        let id = workspace.id.clone();
        tokio::spawn(async move {
            manager
                .spaces
                .reconcile(&*manager, &SpaceSelector::id(&id), repair)
                .await
        })
    };
    guard("the second repair at the repository gate", async {
        while Arc::strong_count(&gate) == queued {
            tokio::task::yield_now().await;
        }
    })
    .await;
    manager
        .spaces
        .set_state(&workspace.id, WorkspaceState::Failed, None)
        .await?;
    drop(held_git);

    second
        .await?
        .expect_err("the unfinished rename cannot be repaired");
    assert_eq!(
        manager.spaces.workspace_by_id(&workspace.id).await?.state,
        WorkspaceState::Failed
    );
    Ok(())
}

fn gone(launch_recorded: bool) -> Processes {
    Processes {
        wrapper: None,
        owned: Vec::new(),
        group_candidates: Vec::new(),
        unreadable: Vec::new(),
        launch_recorded,
    }
}

#[test]
fn repair_clears_an_execution_without_launch_identity_only_once_acknowledged() {
    let repair = ReconcileOptions {
        repair: true,
        ..ReconcileOptions::default()
    };
    let acknowledged = ReconcileOptions {
        acknowledge_stopped: true,
        ..repair
    };
    assert!(clearable(false, &gone(true), repair));
    assert!(!clearable(false, &gone(false), repair));
    assert!(clearable(false, &gone(false), acknowledged));
}

#[tokio::test]
async fn repair_of_all_fails_only_the_workspace_whose_directory_is_gone() -> Result<()> {
    let manager = Fixture::new().await;
    let path = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(path.to_string_lossy().into_owned().into(), None, None)
        .await?;
    manager
        .create_workspace(&repo.id, "healthy".into(), None, None, None)
        .await?;
    let missing = manager
        .create_workspace(&repo.id, "missing".into(), None, None, None)
        .await?;
    std::fs::remove_dir_all(&missing.path)?;

    let repair = ReconcileOptions {
        repair: true,
        ..Default::default()
    };
    let reports = manager
        .spaces
        .reconcile_workspaces(&*manager, None, repair)
        .await?;

    let outcomes: Vec<_> = reports
        .iter()
        .map(|report| {
            (
                report.workspace.name.as_str(),
                &report.directory,
                report.workspace.state,
            )
        })
        .collect();
    assert_eq!(
        outcomes,
        [
            ("healthy", &DirectoryState::Valid, WorkspaceState::Ready),
            ("missing", &DirectoryState::Missing, WorkspaceState::Failed),
        ]
    );
    assert!(
        reports[1].issues[0].contains("The workspace directory is missing"),
        "{:?}",
        reports[1].issues
    );
    Ok(())
}
