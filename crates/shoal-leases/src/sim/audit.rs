//! Audit trail for clean-device requests. Persisted before any destructive
//! simctl action and retained after the workspace is gone.
use anyhow::{Result, ensure};
use shoal_ids::execution_ids::ExecutionId;

use super::{SimRequest, Simulator};
use crate::{Leases, allocation::Allocation, daemon::Daemon, model::Workspace, time::UnixTime};
use shoal_protocol::approvals::DecisionStatus;
pub use shoal_protocol::sim::{
    AuditEntry, CleanAction, CleanRequest, CleanRequestStatus, EvictedDevice,
};
use shoal_protocol::space_names::SpaceSelector;

pub(crate) mod records;
#[cfg(feature = "test-support")]
pub use records::insert as record_clean_request;
pub use records::interrupt as interrupt_clean_requests;

/// Every clean request the store records, newest first, as the daemon's
/// tests read them.
#[cfg(any(test, feature = "test-support"))]
pub fn recorded_clean_requests(state: &shoal_store::State) -> Vec<CleanRequest> {
    (records::history(state, None, u32::MAX, None).into_iter())
        .map(|entry| entry.request)
        .collect()
}

/// Operations on the client type [`CleanRequest`] that only the `shoal` command uses.
pub(super) trait CleanRequestExt {
    /// Record an idle device about to be deleted to make room.
    fn record_eviction(&mut self, sim: &Simulator);

    /// Record the device the request will use and how it becomes clean.
    fn record_selection(&mut self, sim: &Simulator, needs_reset: bool);

    /// Record how the allocation ended. Only a busy outcome, including a
    /// pending approval, lets the same request ID retry.
    fn record_outcome(&mut self, result: &Result<Allocation<Box<Simulator>>>);
}

impl CleanRequestExt for CleanRequest {
    fn record_eviction(&mut self, sim: &Simulator) {
        self.evicted.push(EvictedDevice {
            id: sim.id.clone(),
            udid: sim.udid.clone(),
            installed_apps: sim.installed_apps,
        });
        self.action = Some(CleanAction::CreateAfterEviction);
    }

    fn record_selection(&mut self, sim: &Simulator, needs_reset: bool) {
        self.simulator_id = Some(sim.id.clone());
        self.udid = sim.udid.clone();
        self.apps_removed = needs_reset.then_some(sim.installed_apps).flatten();
        if self.action.is_none() {
            self.action = Some(if needs_reset {
                CleanAction::Erase
            } else {
                CleanAction::Create
            });
        }
    }

    fn record_outcome(&mut self, result: &Result<Allocation<Box<Simulator>>>) {
        self.updated_at = UnixTime::now();
        match result {
            Ok(Allocation::Granted(sim)) => {
                self.status = CleanRequestStatus::Acquired;
                self.simulator_id = Some(sim.id.clone());
                self.udid = sim.udid.clone();
            }
            Ok(Allocation::Busy(message)) => {
                self.status = CleanRequestStatus::Busy;
                self.error = Some(message.clone());
            }
            Ok(Allocation::Approval(request)) => {
                self.status = if request.status == DecisionStatus::Denied {
                    CleanRequestStatus::Failed
                } else {
                    CleanRequestStatus::Busy
                };
                self.error = Some(format!(
                    "approval {} ({})",
                    request.status,
                    request.number.approval()
                ));
            }
            Err(error) => {
                self.status = CleanRequestStatus::Failed;
                self.error = Some(format!("{error:#}"));
            }
        }
    }
}

impl Leases {
    /// Record a clean request before acting on it. A busy request may be
    /// retried under the same ID; anything else needs a new one.
    pub async fn start_clean_request(
        &self,
        workspace: &Workspace,
        request: &SimRequest,
        execution_id: Option<ExecutionId>,
    ) -> Result<CleanRequest> {
        uuid::Uuid::parse_str(&request.request_id)?;
        let audit = CleanRequest {
            workspace_id: workspace.id.clone(),
            workspace_name: workspace.name.clone(),
            repository_id: workspace.repository_id().clone(),
            execution_id,
            requested_at: UnixTime::now(),
            updated_at: UnixTime::now(),
            attempts: 1,
            request: request.clone(),
            status: CleanRequestStatus::Requested,
            action: None,
            simulator_id: None,
            udid: None,
            apps_removed: None,
            erase_completed: false,
            evicted: vec![],
            error: None,
        };
        // Audit persistence is required before any destructive action. No FK to
        // workspaces: deleting a worktree must not delete its accountability trail.
        self.store.write(move |db| records::begin(db, audit)).await
    }

    /// Persist the allocation outcome of a clean request started by
    /// `start_clean_request`.
    pub(super) async fn finish_clean_request(
        &self,
        mut audit: CleanRequest,
        result: &Result<Allocation<Box<Simulator>>>,
    ) -> Result<()> {
        audit.record_outcome(result);
        self.record_clean_progress(&audit).await
    }

    /// Persist what the clean request `audit` did so far, refusing one no
    /// longer in progress, before the next destructive action.
    pub(super) async fn record_clean_progress(&self, audit: &CleanRequest) -> Result<()> {
        let audit = audit.clone();
        self.store
            .write(move |db| records::record(db, &audit))
            .await
    }

    /// The clean requests of the workspace `selector` names, or of all of
    /// them, newest first.
    pub async fn clean_history(
        &self,
        daemon: &dyn Daemon,
        selector: Option<&SpaceSelector>,
        limit: u32,
        before: Option<i64>,
    ) -> Result<Vec<AuditEntry>> {
        let owner = self.workspace_filter(daemon, selector).await?;
        ensure!(
            (1..=50).contains(&limit),
            "history limit must be between 1 and 50"
        );
        Ok(records::history(
            &self.store.state(),
            owner.as_ref(),
            limit,
            before,
        ))
    }
}
