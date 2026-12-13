use super::{Snapshot, Staging};
use crate::daemon::Records;
use anyhow::Result;
use shoal_core::process::{DirectoryUsers, identity};
use shoal_daemon_base::{
    alerts::{self, About, AlertKind, NewAlert},
    callers::Caller,
};
use shoal_ids::{execution_ids::ExecutionId, space_ids::SpaceId};
use shoal_protocol::{
    cleanup::{OutputOutcome, OutputSkip as Skip},
    events::SpaceEvent,
    model::{EventCause, Workspace},
    state::WorkspaceState,
};
use shoal_store::{State, Write};
use std::{collections::HashSet, sync::Arc};

#[derive(Clone)]
pub(super) struct Activity {
    caller: SpaceId,
    execution: Option<ExecutionId>,
    ancestors: Vec<u32>,
    records: Arc<dyn Records>,
}

pub(super) struct Swap {
    pub workspace: Workspace,
    pub staging: Staging,
    pub snapshot: Arc<Snapshot>,
    pub changed: HashSet<String>,
    pub bytes: u64,
}

impl Activity {
    pub fn new(caller: &Caller, pid: u32, records: Arc<dyn Records>) -> Self {
        let ancestors = std::iter::successors(Some(pid), |pid| {
            identity::parent_of(&identity::capture(*pid).ok()??)
        })
        .take_while(|pid| *pid > 1)
        .take(128)
        .collect();
        Self {
            caller: caller.space_id.clone(),
            execution: caller.execution_id().cloned(),
            ancestors,
            records,
        }
    }

    pub fn busy(&self, state: &State, ws: &Workspace) -> Option<Skip> {
        let Some(tree) = shoal_store::spaces::workspace_row(state, &ws.id) else {
            return Some(Skip::NoWorktree);
        };
        if tree.state != WorkspaceState::Ready
            || tree.id != ws.repository.worktree.id
            || tree.path != ws.path
        {
            return Some(Skip::NotReady);
        }
        for id in self
            .records
            .spaces()
            .worktree_users(state, &tree.id)
            .into_iter()
            .chain([ws.id.clone()])
        {
            for run in shoal_store::executions::of_space(state, &id) {
                let agent = run.details.agent.as_ref();
                if self.caller == ws.id
                    && id == ws.id
                    && agent.is_some()
                    && self.execution.as_ref() == Some(&run.id)
                {
                    continue;
                }
                let name = agent.map_or("command", |a| a.name());
                return Some(Skip::Execution(format!("{name} {}", run.id)));
            }
        }
        None
    }

    pub async fn process(&self, users: &DirectoryUsers, ws: &Workspace) -> Result<Option<Skip>> {
        let excluded = if self.caller == ws.id {
            self.ancestors.as_slice()
        } else {
            &[]
        };
        Ok(users
            .activity_except(&ws.path, excluded)
            .await?
            .into_iter()
            .next()
            .map(Skip::Process))
    }

    pub fn apply(&self, tx: &Write<'_>, swap: Swap) -> Result<OutputOutcome> {
        let ws = &swap.workspace;
        if let Some(reason) = self.busy(&tx.state(), ws) {
            return Ok(OutputOutcome::Skipped(reason));
        }
        swap.staging.swap(&ws.path, &swap.snapshot.paths)?;
        swap.snapshot.reset_times(&ws.path, &swap.changed)?;
        self.record(tx, ws, swap.bytes)?;
        Ok(OutputOutcome::Reset { bytes: swap.bytes })
    }

    fn record(&self, tx: &Write<'_>, ws: &Workspace, bytes: u64) -> Result<()> {
        shoal_store::journal::append_caused(
            tx,
            &ws.id,
            SpaceEvent::OutputsReset { bytes },
            Some(EventCause::Requested),
            None,
        )?;
        if self.caller != ws.id && ws.agent.is_some() {
            let message = "Shoal reset the build output to the seed. The next build reuses the seed’s artifacts and rebuilds what the branch changed.";
            let alert = NewAlert::shoal(
                AlertKind::OutputsReset,
                About::space(&ws.name, &ws.id),
                message.into(),
            );
            alerts::insert(tx, Some(&ws.id), &alert, false, false)?;
        }
        Ok(())
    }
}
