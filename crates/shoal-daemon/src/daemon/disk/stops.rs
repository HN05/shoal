use super::{Disk, Filesystem, Manager, log};
use crate::daemon::{agents::Protection, notifications::AlertKind};
use crate::model::Workspace;
use anyhow::Result;
use shoal_daemon_base::{jobs::JobStop, notifications::work_stopped};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{agent_ends::EndCause, space_names::SpaceSelector};
use shoal_selectors::Selector;
use shoal_store::tree::TrackedAgents;

pub(super) fn disk_stop(settings: &Disk, path: &std::path::Path, free_bytes: u64) -> JobStop {
    JobStop::DiskSpace {
        path: path.to_owned(),
        free_bytes,
        stop_gib: settings.stop_free_gib,
        resume_gib: settings.cleanup_free_gib,
    }
}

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
        cause: disk_stop(settings, &filesystem.path, filesystem.free).cause(),
        between_turns: false,
    };
    // Read before the stop, which leaves no agent running to tell.
    let running = manager.spaces.tracked_agents(manager).await;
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
    let workspaces = workspaces_with_unprotected_executions(manager).await?;
    let (low, cause, running) = (&low, &protection.cause, &running);
    let stops = workspaces.into_iter().map(|id| async move {
        let workspace = manager.spaces.workspace_by_id(&id).await?;
        let (kind, message) = match manager.agents.stop_unprotected(&*manager, &SpaceSelector::id(&id), cause.clone()).await {
            Ok(()) => {
                log!("disk space protection stopped commands in {}: {low}", workspace.name);
                tell_stopped(manager, running.clone(), &workspace, cause).await;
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

/// Tell this machine's owner and the agents that were `running` that the
/// commands of `workspace` stopped for `cause`.
async fn tell_stopped(
    manager: &Manager,
    running: TrackedAgents,
    workspace: &Workspace,
    cause: &EndCause,
) {
    let named = format!("{} ({})", workspace.name, Selector::from(workspace.number));
    let news = work_stopped("the commands", (&workspace.id, named), cause);
    let told = manager
        .coordination
        .tell_machine_and(manager, running, news);
    if let Err(error) = told.await {
        log!(
            "stopped commands of {} not reported: {error:#}",
            workspace.name
        );
    }
}

/// Workspaces with executions other than agents already stopped by protection.
/// This inventory is advisory; stopping rechecks protection under its locks.
async fn workspaces_with_unprotected_executions(manager: &Manager) -> Result<Vec<SpaceId>> {
    let state = manager.store.state();
    let jobs: std::collections::HashSet<&SpaceId> =
        shoal_runner::jobs::claimed_spaces(&state).collect();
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
