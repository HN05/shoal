//! Explicit recovery: inspect first, and change only the records the
//! request names once they are verified.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::workspace::reservation::Reservation;
use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;
use std::collections::HashSet;

use crate::{
    fsutil::off_runtime,
    model::Workspace,
    process::{execution::Processes, identity as process},
    state::WorkspaceState,
    stops::StopRequest,
};
use shoal_protocol::space_names::SpaceSelector;

pub use shoal_protocol::recovery::{DirectoryState, ExecutionReport, ReconcileOptions, Report};

/// Operations on the client type [`Report`] that only the `shoal` command
/// uses.
trait ReportExt {
    fn new(workspace: Workspace) -> Self;

    fn failed(workspace: Workspace, error: &anyhow::Error) -> Self;
}

impl ReportExt for Report {
    fn new(workspace: Workspace) -> Self {
        Self {
            workspace,
            directory: DirectoryState::Unverified,
            moved_to: None,
            executions: vec![],
            changes: vec![],
            issues: vec![],
        }
    }

    fn failed(workspace: Workspace, error: &anyhow::Error) -> Self {
        let mut report = Self::new(workspace);
        report.issues.push(format!("{error:#}"));
        report
    }
}

impl Spaces {
    /// A failure for one workspace becomes an issue in its report rather
    /// than aborting the rest.
    pub async fn reconcile_workspaces(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
        options: ReconcileOptions,
    ) -> Result<Vec<Report>> {
        let workspaces = match selector {
            Some(selector) => vec![self.workspace(selector).await?],
            None => self.list_workspaces().await?,
        };
        let mut reports = Vec::with_capacity(workspaces.len());
        for workspace in workspaces {
            reports.push(
                match self
                    .reconcile(daemon, &SpaceSelector::id(&workspace.id), options)
                    .await
                {
                    Ok(report) => report,
                    Err(error) => Report::failed(workspace, &error),
                },
            );
        }
        Ok(reports)
    }

    pub async fn reconcile(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        options: ReconcileOptions,
    ) -> Result<Report> {
        Self::validate_reconcile_options(options)?;
        let queued = self.workspace(selector).await?;
        // A repair's stop hands over the agent of a chat that became the
        // workspace, so take the hand-overs before the Git gate, as a
        // conversion does.
        let handovers = &self.conversion_handovers;
        handovers
            .hold(self.reconcile_queued(daemon, queued, options))
            .await
    }

    /// Call once the hand-overs are held.
    async fn reconcile_queued(
        &self,
        daemon: &dyn Daemon,
        queued: Workspace,
        options: ReconcileOptions,
    ) -> Result<Report> {
        // Serializes with branch creation and main updates. The state
        // reservation below keeps out new executions, removal, stop and
        // resource claims during the repair.
        let _guard = self.gates.lock_git(queued.repository_id()).await;
        // Read again: a repair that held the gate meanwhile may have changed
        // it.
        let workspace = self.workspace_by_id(&queued.id).await?;
        let mut report = Report::new(workspace.clone());
        let reserved = self
            .prepare_reconcile(daemon, &workspace, options, &mut report)
            .await?;
        let result = self
            .reconcile_reserved(daemon, &workspace, options, &mut report)
            .await;
        if let Some(reserved) = reserved {
            self.finalize_repair(&workspace, reserved, &result, &mut report)
                .await?;
        }
        result?;
        Ok(report)
    }

    fn validate_reconcile_options(options: ReconcileOptions) -> Result<()> {
        ensure!(
            options.repair || !(options.stop || options.acknowledge_stopped || options.reclaim),
            "stopping, acknowledging stopped processes and reclaiming need repair"
        );
        Ok(())
    }

    /// Returns the reservation of a repair.
    async fn prepare_reconcile(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        options: ReconcileOptions,
        report: &mut Report,
    ) -> Result<Option<Reservation>> {
        self.stop_for_reconcile(daemon, workspace, options, report)
            .await?;
        if !options.repair {
            return Ok(None);
        }
        self.reserve_lifecycle(&workspace.id, WorkspaceState::Reconciling)
            .await
            .map(Some)
    }

    async fn stop_for_reconcile(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        options: ReconcileOptions,
        report: &mut Report,
    ) -> Result<()> {
        if !options.stop {
            return Ok(());
        }
        // Connected wrappers handle their own foreground process groups.
        let running = self
            .workspace_executions(&workspace.id)
            .await?
            .iter()
            .any(|e| e.state.connected());
        let quiescent = matches!(
            workspace.state,
            WorkspaceState::Ready | WorkspaceState::Failed
        );
        if running
            && quiescent
            && let Err(error) = daemon
                .agents()
                .stop_space(&SpaceSelector::id(&workspace.id), StopRequest::repair())
                .await
        {
            report.issues.push(format!("connected stop: {error:#}"));
        }
        Ok(())
    }

    async fn finalize_repair(
        &self,
        workspace: &Workspace,
        reserved: Reservation,
        result: &Result<()>,
        report: &mut Report,
    ) -> Result<()> {
        let state = if result.is_err() {
            reserved.previous()
        } else if matches!(report.directory, DirectoryState::Valid) && report.issues.is_empty() {
            WorkspaceState::Ready
        } else {
            WorkspaceState::Failed
        };
        let error = result
            .as_ref()
            .err()
            .map(|e| format!("reconciliation failed: {e:#}"))
            .or_else(|| (!report.issues.is_empty()).then(|| report.issues.join("; ")));
        self.finish_lifecycle(reserved, state, error).await?;
        self.touch(&workspace.id).await;
        report.workspace = self.workspace_by_id(&workspace.id).await?;
        Ok(())
    }

    async fn reconcile_reserved(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        options: ReconcileOptions,
        report: &mut Report,
    ) -> Result<()> {
        let workspace = if !off_runtime::try_exists(&workspace.path).await? {
            // No HEAD remains to reconcile. Shared removal verifies deletion,
            // releases leases and cascades the reserved rename name.
            workspace.clone()
        } else if options.repair {
            if self
                .finish_branch_change(daemon, workspace, options.reclaim)
                .await?
            {
                report
                    .changes
                    .push("Reconciled interrupted branch change".into());
            }
            self.workspace_by_id(&workspace.id).await?
        } else {
            self.ensure_no_pending_rename(&workspace.id).await?;
            workspace.clone()
        };
        let workspace = &workspace;
        self.reconcile_directory(daemon, workspace, options, report)
            .await?;
        let executions = self.workspace_executions(&workspace.id).await?;
        let ids: HashSet<_> = executions.iter().map(|e| e.id.clone()).collect();
        let mut scan = self.inventories.scan(ids.clone()).await?;
        for execution in executions {
            let entry = self
                .reconcile_execution(
                    daemon, workspace, &execution, options, report, &mut scan, &ids,
                )
                .await?;
            report.executions.push(entry);
        }
        if !options.repair && workspace.state != WorkspaceState::Ready && report.issues.is_empty() {
            report.issues.push(match &workspace.error {
                Some(error) => format!(
                    "{error}. To keep the workspace without retrying the failed setup, run shoal setup --skip"
                ),
                None => format!(
                    "Workspace state: {}. Run shoal status for details",
                    workspace.state
                ),
            });
        }
        if options.repair
            && matches!(report.directory, DirectoryState::Valid)
            && report.issues.is_empty()
            && workspace.state == WorkspaceState::Failed
        {
            report.changes.push(
                "The workspace is ready again. Shoal kept its files, branches and resource leases"
                    .into(),
            );
        }
        Ok(())
    }

    async fn reconcile_directory(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        options: ReconcileOptions,
        report: &mut Report,
    ) -> Result<()> {
        if off_runtime::try_exists(&workspace.path).await? {
            match self
                .verify_and_record_worktree(daemon, workspace, options.repair)
                .await
            {
                Ok(verified) => {
                    report.directory = DirectoryState::Valid;
                    if verified.identity? {
                        report.changes.push("Recorded Git worktree identity".into());
                    }
                }
                Err(error) if options.reclaim => match self.reclaim_worktree(daemon, workspace).await {
                    Ok(()) => {
                        report.directory = DirectoryState::Valid;
                        report.changes.push(format!(
                            "Reclaimed the worktree at its recorded path after: {error:#}"
                        ));
                    }
                    Err(refused) => report.issues.push(format!(
                        "Shoal could not verify worktree ownership ({error:#}) or reclaim the worktree ({refused:#})"
                    )),
                },
                Err(error) => report.issues.push(format!(
                    "Shoal could not verify worktree ownership ({error:#}). If {path} still belongs to this workspace, run shoal adopt {path}",
                    path = workspace.path.display()
                )),
            }
            return Ok(());
        }
        report.directory = DirectoryState::Missing;
        match self.missing_worktree(workspace).await {
            Ok(Some(path)) => {
                report.directory = DirectoryState::Moved;
                report.moved_to = Some(path.clone());
                report.issues.push(format!(
                    "Shoal found the worktree at {}. Move it back to the recorded path before using this workspace",
                    path.display()
                ));
            }
            Ok(None) => report.issues.push(
                "The workspace directory is missing. Shoal will remove the workspace record during cleanup or when you run shoal rm. The branch will remain".into(),
            ),
            Err(error) => report
                .issues
                .push(format!("Missing worktree cannot be verified: {error:#}")),
        }
        Ok(())
    }

    /// Optionally stops and clears it.
    #[expect(
        clippy::too_many_arguments,
        reason = "the execution, its workspace and the reconciliation's state, beside the daemon"
    )]
    async fn reconcile_execution(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        execution: &crate::model::Execution,
        options: ReconcileOptions,
        report: &mut Report,
        scan: &mut process::Scan,
        ids: &HashSet<ExecutionId>,
    ) -> Result<ExecutionReport> {
        let connected = daemon.executions().execution_connected(&execution.id).await;
        let agents = daemon.executions().agent_wrappers().await?;
        let mut processes = Processes::inspect(execution, &workspace.path, scan, &agents).await?;
        if options.stop && !connected {
            let inventory = (&self.inventories, scan, ids, agents.as_slice());
            processes =
                stop_survivors(execution, &workspace.path, processes, report, inventory).await?;
        }
        let mut notes = execution_notes(connected, &processes);
        let mut cleared = false;
        if clearable(connected, &processes, options) {
            match self
                .clear_stopped_execution(daemon, workspace, &execution.id)
                .await?
            {
                Clearance::Cleared => {
                    cleared = true;
                    report
                        .changes
                        .push(format!("Cleared stopped execution {}", execution.id));
                }
                Clearance::DirectoryInUse(users) => notes.push(format!(
                    "Processes still use the directory: {}",
                    users.join(", ")
                )),
            }
        }
        if !connected && !cleared {
            report
                .issues
                .push(format!("Execution {} remains unresolved", execution.id));
        }
        Ok(ExecutionReport {
            id: execution.id.clone(),
            state: execution.state,
            connected,
            wrapper_alive: processes.wrapper.is_some(),
            unverified_processes: processes.unverified(),
            processes: processes.owned,
            unreadable_processes: processes.unreadable,
            cleared,
            notes,
        })
    }

    /// Refuses while processes still use the workspace directory: even an
    /// explicit acknowledgement cannot ignore visible cwd users.
    async fn clear_stopped_execution(
        &self,
        daemon: &dyn Daemon,
        workspace: &Workspace,
        id: &ExecutionId,
    ) -> Result<Clearance> {
        let users = if off_runtime::is_dir(&workspace.path).await? {
            crate::process::in_directory(&workspace.path).await?
        } else {
            vec![]
        };
        if !users.is_empty() {
            return Ok(Clearance::DirectoryInUse(users));
        }
        daemon.stops().forget_execution(id).await?;
        Ok(Clearance::Cleared)
    }
}

enum Clearance {
    Cleared,
    DirectoryInUse(Vec<String>),
}

/// Rescans the executions `ids` into `scan` with `inventories`. The
/// executions whose wrappers are `agents` own their agents.
async fn stop_survivors(
    execution: &crate::model::Execution,
    workspace: &std::path::Path,
    processes: Processes,
    report: &mut Report,
    (inventories, scan, ids, agents): (
        &process::Inventories,
        &mut process::Scan,
        &HashSet<ExecutionId>,
        &[process::Identity],
    ),
) -> Result<Processes> {
    if processes.stop().await? {
        report.changes.push(format!(
            "Stopped remaining processes for execution {}",
            execution.id
        ));
    }
    // A surviving process can fork while stopping, so rescan rather than
    // assume that signalling the original list finished the job.
    *scan = inventories.scan(ids.clone()).await?;
    Processes::inspect(execution, workspace, scan, agents).await
}

/// Repair may clear an execution only when `options` ask for it and the
/// evidence proves it ended.
fn clearable(connected: bool, processes: &Processes, options: ReconcileOptions) -> bool {
    options.repair
        && !connected
        && !processes.has_survivors()
        // An acknowledgement can cover a missing launch identity, but
        // never an environment that could not be inspected.
        && processes.unreadable.is_empty()
        && (processes.visibility_complete() || options.acknowledge_stopped)
}

/// Explains what keeps an execution from being a provably stale record.
fn execution_notes(connected: bool, processes: &Processes) -> Vec<String> {
    let mut notes = Vec::new();
    if connected {
        notes.push("The execution is still connected".into());
    }
    if !connected && processes.wrapper.is_some() {
        notes.push("The execution wrapper is still running".into());
    }
    if !processes.owned.is_empty() {
        notes.push(format!(
            "Processes still running for this execution: {}",
            processes.owned.len()
        ));
    }
    if !processes.launch_recorded {
        notes.push("Shoal lacks the launch details needed to verify that execution ended. Check for running processes before confirming shoal stop".into());
    }
    if !processes.unreadable.is_empty() {
        notes.push(format!(
            "Process environments Shoal could not inspect for this user: {}",
            processes.unreadable.len()
        ));
    }
    if !processes.unverified().is_empty() {
        notes.push("Check the remaining processes manually. Shoal cannot verify that they belong to this execution and will leave them running".into());
    }
    notes
}

#[cfg(test)]
mod tests;
