//! A launch that starts the worker of an existing workspace, with no space
//! created, in place of its stopped agent where the launch replaces that.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::scope::Requester;
use anyhow::{Context as _, Result};
use shoal_protocol::launches::{Launch, LaunchSource, SpaceChoice};
use shoal_protocol::protocol::{Launched, Started};
use shoal_protocol::space_names::SpaceSelector;

use super::{blockers::AgentWork, shape::Shape, space::agent_request};
use crate::{
    model::Workspace,
    protocol::operations::LaunchRequest,
    scope::{Caller, ScopeRefusal},
};

impl Shape {
    async fn worker_issues<'a>(
        &self,
        daemon: &dyn Daemon,
        workspace: &'a Workspace,
    ) -> Result<AgentWork<'a>> {
        let settings = if workspace.checkout.is_pending() {
            daemon
                .settings()
                .repository_settings_with_templates(workspace.repository_id())
                .await?
        } else {
            daemon
                .settings()
                .workspace_settings_with_templates(workspace)
                .await?
        };
        let mode = crate::config::modes::get(&settings.modes, &self.mode)?;
        Ok(if mode.implements {
            AgentWork::of(workspace)
        } else {
            AgentWork::on(Some(workspace.repository_id()), None)
        })
    }
}

impl Spaces {
    /// On the workspace's issue unless the launch names a task, once what
    /// blocks it is done. The agent it names, else `agents.default`, refused
    /// without either. A launch that replaces the workspace's stopped agent
    /// discards it as it queues. The workspace reads what the launch names
    /// before its agent queues, so the agent starts with those worktrees.
    pub(super) async fn launch_worker(
        &self,
        daemon: &dyn Daemon,
        launch: Launch,
        shape: Shape,
        source: LaunchSource,
        caller: &Caller,
    ) -> Result<Launched> {
        let mut selector = worker_selector(&launch)?;
        let mut workspace = self.workspace(&selector).await?;
        let request = agent_request(&launch, &shape.mode, source);
        if !caller.controls_every_space() {
            let allowed = self
                .ensure_worker_allowed(daemon, caller, &mut selector, &request)
                .await;
            ScopeRefusal::of(allowed)?;
        }
        let work = shape.worker_issues(daemon, &workspace).await?;
        let blockers = self.launch_blockers(daemon, &launch, work, caller).await?;
        if !launch.reads.is_empty() {
            let reads = self.check_reads(daemon, caller, &launch.reads).await?;
            workspace.accesses = self.read(daemon, &workspace.id, &reads).await?;
        }
        let entry = daemon
            .queue()
            .queue_agent(&selector, request, blockers, None)
            .await?;
        Ok(queued(workspace, entry))
    }

    /// Refuses short of queuing: a workspace outside a scoped caller's tree,
    /// permissions it does not hold, blockers no one knows, and an agent of
    /// the workspace's own it does not replace. Returns the workspace.
    pub(super) async fn check_worker(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        caller: &Caller,
    ) -> Result<Workspace> {
        let mut selector = worker_selector(launch)?;
        if !caller.controls_every_space() {
            let (mode, given) = (Some(&shape.mode), &launch.permissions);
            daemon
                .agents()
                .ensure_may_replace(caller, &mut selector, launch.replace)
                .await?;
            daemon
                .coordination()
                .worker_target(
                    daemon.coordination_daemon(),
                    caller,
                    &mut selector,
                    mode,
                    given,
                )
                .await?;
        }
        let workspace = self.workspace(&selector).await?;
        self.check_named_blockers(daemon, launch, Some(workspace.repository_id()), caller)
            .await?;
        self.check_takes_worker(daemon, launch, &workspace).await?;
        self.check_reads(daemon, caller, &launch.reads).await?;
        Ok(workspace)
    }

    /// Refuses while the workspace has an agent of its own that the launch
    /// does not replace, as queuing it refuses it.
    pub(super) async fn check_takes_worker(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        workspace: &Workspace,
    ) -> Result<()> {
        let space = self.space(&SpaceSelector::id(&workspace.id)).await?;
        match launch.replace {
            true => daemon.agents().ensure_replaceable(&space).await,
            false => daemon.queue().ensure_takes_worker(&space).await,
        }
    }

    /// Also refuses starting regardless of the limits where the caller may
    /// not.
    async fn ensure_worker_allowed(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &mut SpaceSelector,
        launch: &LaunchRequest,
    ) -> Result<()> {
        let (mode, given) = (launch.mode.as_ref(), &launch.narrowing);
        (daemon
            .agents()
            .ensure_may_replace(caller, selector, launch.replace))
        .await?;
        let target = daemon
            .coordination()
            .worker_target(daemon.coordination_daemon(), caller, selector, mode, given)
            .await?;
        if launch.now {
            (daemon.coordination().authorize_start_ahead_of_queue(
                daemon.coordination_daemon(),
                caller,
                "start",
                target,
            ))
            .await?;
        }
        Ok(())
    }
}

fn queued(workspace: Workspace, entry: crate::model::QueueEntry) -> Launched {
    Launched {
        space: Box::new(workspace.into()),
        entry: Some(Box::new(entry)),
        warnings: Vec::new(),
        start: Started::Worker,
        machine: None,
        placement: None,
    }
}

/// The workspace whose own agent the launch starts. Refuses
/// `--disposable`, which applies to a new space.
fn worker_selector(launch: &Launch) -> Result<SpaceSelector> {
    anyhow::ensure!(
        !launch.disposable,
        "--disposable applies to a new space, and --in starts the workspace's own agent; start a chat there with --mode chat"
    );
    (launch.in_workspace.as_ref())
        .and_then(SpaceChoice::named)
        .cloned()
        .context("the launch names no workspace")
}

#[cfg(test)]
mod tests;
