use super::{Disk, Filesystem, Manager, log};
use crate::daemon::{agent_queue::OneShotStop, agents::Protection, notifications::AlertKind};
use anyhow::Result;
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{agent_ends::EndCause, space_names::SpaceSelector};
use shoal_selectors::Selector;

/// Stop every running agent through protection, so it restores once free
/// space recovers, then the remaining executions but CI jobs' as `shoal stop`
/// does, saving what `shoal resume` restores. Executions started while space
/// stays this low stop on the next check.
pub(super) async fn stop_executions(
    manager: &Manager,
    settings: &Disk,
    filesystem: &Filesystem,
) -> Result<()> {
    let low = format!(
        "free disk space is below {} GiB at {} ({:.1} GiB free)",
        settings.stop_free_gib,
        filesystem.path.display(),
        filesystem.free as f64 / f64::from(1 << 30)
    );
    let protection = Protection {
        cause: EndCause::DiskSpace {
            path: filesystem.path.clone(),
            free_bytes: filesystem.free,
            stop_gib: settings.stop_free_gib,
            resume_gib: settings.cleanup_free_gib,
        },
        between_turns: false,
    };
    for agent in manager
        .agents
        .stop_agents_for_disk_space(manager, &protection)
        .await
    {
        log!(
            "disk space protection stopped {} in {}: {low}",
            agent.name,
            agent.workspace
        );
    }
    let oneshots = manager.agents.agent_queue().stop_oneshots(OneShotStop::All);
    if oneshots > 0 {
        log!("disk space protection stopped {oneshots} one-shot agent runs: {low}");
    }
    let workspaces = workspaces_with_unprotected_executions(manager).await?;
    let (low, cause) = (&low, &protection.cause);
    let stops = workspaces.into_iter().map(|id| async move {
        let workspace = manager.spaces.workspace_by_id(&id).await?;
        let (kind, message) = match manager.agents.stop_unprotected(&*manager, &SpaceSelector::id(&id), cause.clone()).await {
            Ok(()) => {
                log!("disk space protection stopped commands in {}: {low}", workspace.name);
                (
                    AlertKind::AgentStopped,
                    format!(
                        "Stopped tracked commands: {low}; free disk space, then shoal resume {} lists them",
                        Selector::from(workspace.number)
                    ),
                )
            }
            Err(error) => {
                log!("disk space protection could not stop {}: {error:#}", workspace.name);
                (
                    AlertKind::StopFailed,
                    // Repeated failures collapse, so the message omits free space.
                    format!(
                        "Could not stop tracked executions while disk space is critical at {}: {error:#}",
                        filesystem.path.display()
                    ),
                )
            }
        };
        manager.coordination.notify_space(manager, &workspace.name, &workspace.id, kind, message).await;
        anyhow::Ok(())
    });
    for result in futures_util::future::join_all(stops).await {
        if let Err(error) = result {
            log!("disk space protection: {error:#}");
        }
    }
    Ok(())
}

/// Workspaces with executions other than agents already stopped by protection.
/// This inventory is advisory; stopping rechecks protection under its locks.
async fn workspaces_with_unprotected_executions(manager: &Manager) -> Result<Vec<SpaceId>> {
    let state = manager.store.state();
    let jobs: std::collections::HashSet<&SpaceId> =
        shoal_runner::jobs::claimed_workspaces(&state).collect();
    let executions: Vec<(ExecutionId, SpaceId)> = (shoal_store::execution_spaces(&state)
        .into_iter())
    .filter(|(_, space)| !jobs.contains(space))
    .collect();
    let mut workspaces = Vec::new();
    for (execution, workspace) in executions {
        if !manager.agents.agent_was_overloaded(&execution).await
            && !workspaces.contains(&workspace)
        {
            workspaces.push(workspace);
        }
    }
    Ok(workspaces)
}
