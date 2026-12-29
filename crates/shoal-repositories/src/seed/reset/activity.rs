use super::{Snapshot, Staging};
use crate::daemon::Records;
use anyhow::Result;
use shoal_daemon_base::{
    alerts::{self, About, AlertKind, NewAlert},
    callers::Caller,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    cleanup::{OutputOutcome, OutputSkip as Skip},
    events::SpaceEvent,
    model::{EventCause, Workspace},
    state::WorkspaceState,
};
use shoal_store::{State, Write};
use std::sync::Arc;

#[derive(Clone)]
pub(super) struct Activity {
    caller: Option<SpaceId>,
    records: Arc<dyn Records>,
}

pub(super) struct Swap {
    pub workspace: Workspace,
    pub staging: Staging,
    pub snapshot: Arc<Snapshot>,
    pub bytes: u64,
}

/// Check that the worktree is as `expected` and no `shoal run` uses it.
pub(in crate::seed) fn check_commands(
    state: &State,
    ws: &Workspace,
    expected: WorkspaceState,
) -> Result<(), Skip> {
    let Some(tree) = shoal_store::spaces::workspace_row(state, &ws.id) else {
        return Err(Skip::NoWorktree);
    };
    if tree.state != expected || tree.id != ws.repository.worktree.id || tree.path != ws.path {
        return Err(Skip::NotReady);
    }
    for space in shoal_store::spaces::working_in(state, &tree.id) {
        if let Some(run) = shoal_store::executions::of_space(state, &space.id)
            .into_iter()
            .find(|run| run.details.shoal_run)
        {
            return Err(Skip::Execution(format!("command {}", run.id)));
        }
    }
    Ok(())
}

impl Activity {
    pub fn new(caller: Option<&Caller>, records: Arc<dyn Records>) -> Self {
        Self {
            caller: caller.map(|caller| caller.space_id.clone()),
            records,
        }
    }

    pub fn for_disk_space(&self) -> bool {
        self.caller.is_none()
    }

    /// A CI job's steps build without `shoal run`, so its claim blocks the
    /// reset from the start of its workspace to the end of the job.
    pub fn check(
        &self,
        state: &State,
        ws: &Workspace,
        expected: WorkspaceState,
    ) -> Result<(), Skip> {
        check_commands(state, ws, expected)?;
        let jobs = self.records.jobs();
        if shoal_store::spaces::working_in(state, &ws.repository.worktree.id)
            .into_iter()
            .any(|space| jobs.claimed(state, &space.id))
        {
            return Err(Skip::Execution("CI job".into()));
        }
        Ok(())
    }

    pub(super) fn apply(&self, tx: &Write<'_>, swap: Swap) -> Result<OutputOutcome> {
        let ws = &swap.workspace;
        if let Err(reason) = self.check(&tx.state(), ws, WorkspaceState::Updating) {
            return Ok(OutputOutcome::Skipped(reason));
        }
        swap.staging.swap(&ws.path, &swap.snapshot.paths)?;
        self.record(tx, ws, swap.bytes)?;
        Ok(OutputOutcome::Reset { bytes: swap.bytes })
    }

    fn record(&self, tx: &Write<'_>, ws: &Workspace, bytes: u64) -> Result<()> {
        shoal_store::journal::append_caused(
            tx,
            &ws.id,
            SpaceEvent::OutputsReset { bytes },
            Some(match self.caller {
                Some(_) => EventCause::Requested,
                None => EventCause::DiskSpace,
            }),
            None,
        )?;
        if self.caller.as_ref() != Some(&ws.id) && ws.agent.is_some() {
            let message = "Shoal reset the build output to the seed. The next build reuses the seed’s artifacts and rebuilds what the branch changed.";
            let alert = NewAlert::shoal(
                AlertKind::OutputsReset,
                About::space(&ws.name, &ws.id),
                message.into(),
            );
            alerts::insert(tx, Some(&ws.id), &alert, false)?;
        }
        Ok(())
    }
}
