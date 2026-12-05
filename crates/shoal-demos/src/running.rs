//! The demos running now: listing them, stopping them and running a demo's
//! command again.
use shoal_protocol::agent_ends::EndCause;
use std::collections::HashSet;

use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::demos::{Running, validate_name};
use shoal_protocol::space_names::SpaceSelector;

use crate::{
    Demos,
    daemon::{Daemon, Proof},
    model::Execution,
    records,
    starts::Reach,
};

impl Demos {
    /// The running demos of `selector`'s workspace, none of a chat's, or
    /// those of every workspace.
    pub async fn list(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
    ) -> Result<Vec<Running>> {
        let workspace = match selector {
            Some(selector) => {
                let space = daemon.spaces().space(selector).await?;
                if space.worktree().is_none() {
                    return Ok(Vec::new());
                }
                Some(space.id)
            }
            None => None,
        };
        let recorded = self
            .store
            .read(move |db| records::list(db, workspace.as_ref()))
            .await?;
        let mut demos = Vec::new();
        for demo in recorded {
            // Its record goes with its workspace, which a removal may
            // delete meanwhile.
            if let Some(space) = daemon.spaces().find_space(&demo.workspace_id).await? {
                demos.push(demo.running(space.name));
            }
        }
        demos.sort_by(|a, b| (&a.workspace, &a.launch.name).cmp(&(&b.workspace, &b.launch.name)));
        for demo in &mut demos {
            let viewer = self.running_viewer(&demo.execution_id).await?;
            let serving = viewer.filter(|viewer| viewer.serving);
            demo.viewer = demo.launch.viewer(serving.map(|viewer| viewer.port));
        }
        Ok(demos)
    }

    /// Ask the space's demo `name`, or every demo there, to stop, failing
    /// the starts of those not recorded yet. Their records go once their
    /// wrappers finish; a demo whose wrapper has not reconnected since a
    /// daemon restart has its verified processes stopped as `shoal stop`
    /// stops them.
    pub async fn stop(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        name: Option<String>,
    ) -> Result<()> {
        if let Some(name) = &name {
            validate_name(name)?;
        }
        let space = daemon.spaces().space(selector).await?.id;
        let reach = Reach {
            workspace: Some(space.clone()),
            name: name.clone(),
        };
        self.fail_stopped_starts(reach).await?;
        let executions: Vec<ExecutionId> = self
            .list(daemon, Some(&SpaceSelector::id(&space)))
            .await?
            .into_iter()
            .filter(|demo| name.as_ref().is_none_or(|name| *name == demo.launch.name))
            .map(|demo| demo.execution_id)
            .collect();
        (self.stop_executions(daemon, executions, EndCause::DemoStop)).await
    }

    /// Ask every demo of this machine to stop for `cause`, as
    /// [`Self::stop`] stops a space's.
    pub async fn stop_all(&self, daemon: &dyn Daemon, cause: EndCause) -> Result<()> {
        self.fail_stopped_starts(Reach::default()).await?;
        let demos = self.list(daemon, None).await?;
        let executions = demos.into_iter().map(|demo| demo.execution_id).collect();
        self.stop_executions(daemon, executions, cause).await
    }

    /// Ask the demos `executions` run to stop for `cause`, stopping the
    /// verified processes of those whose wrappers are away.
    pub(crate) async fn stop_executions(
        &self,
        daemon: &dyn Daemon,
        executions: Vec<ExecutionId>,
        cause: EndCause,
    ) -> Result<()> {
        let disconnected = daemon.stops().ask_to_stop(executions, cause).await;
        for id in disconnected {
            if let Some(execution) = daemon.executions().execution(&id).await? {
                self.stop_disconnected(daemon, &execution).await?;
            }
        }
        Ok(())
    }

    /// Stop a demo whose wrapper is away. With no child recorded, before its
    /// first run registers or once the last run's stop was proven, nothing
    /// names a process group, so the proof is that nothing carrying the
    /// execution's marker survives and every live process could be read.
    async fn stop_disconnected(&self, daemon: &dyn Daemon, execution: &Execution) -> Result<()> {
        let between_runs = execution.child.is_none() && execution.group_id.is_none();
        if !between_runs {
            return daemon
                .stops()
                .stop_disconnected(execution, Proof::Complete)
                .await;
        }
        (daemon.stops())
            .stop_disconnected(execution, Proof::ForRemoval)
            .await?;
        let scan = (self.inventories)
            .scan(HashSet::from([execution.id.clone()]))
            .await?;
        ensure!(
            (daemon.stops())
                .inspect_execution(execution, &scan)
                .await?
                .command_stopped(),
            "process state of the demo remains uncertain; check its processes, then stop it again"
        );
        daemon.stops().forget_execution(&execution.id).await
    }

    /// Stop the verified processes of the demo `execution` runs, whose
    /// wrapper runs its command again, freeing what it held, short of its
    /// viewer, which outlives the demo's runs; returns whether any ran.
    pub async fn restart_command(
        &self,
        daemon: &dyn Daemon,
        execution: &ExecutionId,
    ) -> Result<bool> {
        // A viewer spawning meanwhile is spared once recorded.
        let spawning = self.viewers.spawn_lock(execution);
        let _spawning = spawning.lock().await;
        let Some(record) = daemon.executions().execution(execution).await? else {
            return Ok(false);
        };
        let scan = (self.inventories)
            .scan(HashSet::from([record.id.clone()]))
            .await?;
        let mut processes = daemon.stops().inspect_execution(&record, &scan).await?;
        if let Some(viewer) = self.running_viewer(execution).await? {
            processes.spare_group(viewer.process.pid);
        }
        processes.stop_owned().await?;
        Ok(!processes.owned.is_empty())
    }
}
