//! The records of executions: those of the agents a test runs.
use std::collections::HashMap;

use anyhow::Result;
use rusqlite::Connection;
use shoal_daemon_base::Absent;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::state::ExecutionState;
use shoal_store::Write;
use shoal_store::among::Among;

use crate::daemon::ExecutionRecords;
use crate::stand_in::Recorded;

/// The executions of the agents a test runs.
impl ExecutionRecords for Recorded {
    fn other_executions(
        &self,
        _: &Connection,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Result<Vec<(SpaceId, ExecutionId)>> {
        let mut executions = self.agents.executions(space);
        executions.retain(|(_, execution)| Some(execution) != own);
        Ok(executions)
    }

    fn running_agents(&self, _: &Connection, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        let executions = self.agents.executions(Some(id));
        Ok(executions
            .into_iter()
            .map(|(_, execution)| execution)
            .collect())
    }

    /// Every agent a test runs has reattached.
    fn agent_states(
        &self,
        db: &Connection,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>> {
        let mut states = HashMap::new();
        for id in among.ids() {
            let running = ExecutionRecords::running_agents(self, db, id)?;
            if !running.is_empty() {
                let running = running.iter().map(|_| ExecutionState::Running).collect();
                states.insert(id.clone(), running);
            }
        }
        Ok(states)
    }

    fn forget_executions(&self, _: &Write<'_>, id: &SpaceId) -> Result<()> {
        self.agents.forget(id);
        Ok(())
    }

    fn forget_command_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        ExecutionRecords::forget_command_executions(&Absent, tx, id)
    }

    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()> {
        ExecutionRecords::interrupt_executions(&Absent, tx)
    }
}

/// The executions of the agents a test runs, which run no command.
pub(crate) struct Commandless(pub(crate) Recorded);

impl ExecutionRecords for Commandless {
    fn other_executions(
        &self,
        db: &Connection,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Result<Vec<(SpaceId, ExecutionId)>> {
        ExecutionRecords::other_executions(&self.0, db, space, own)
    }

    fn running_agents(&self, db: &Connection, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        ExecutionRecords::running_agents(&self.0, db, id)
    }

    fn agent_states(
        &self,
        db: &Connection,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>> {
        ExecutionRecords::agent_states(&self.0, db, among)
    }

    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        ExecutionRecords::forget_executions(&self.0, tx, id)
    }

    fn forget_command_executions(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        Ok(())
    }

    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()> {
        ExecutionRecords::interrupt_executions(&Absent, tx)
    }
}

/// [`Commandless`] executions whose commands cannot be forgotten, as when
/// the store refuses that write.
pub(crate) struct Unforgettable(pub(crate) Recorded);

impl ExecutionRecords for Unforgettable {
    fn other_executions(
        &self,
        db: &Connection,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Result<Vec<(SpaceId, ExecutionId)>> {
        ExecutionRecords::other_executions(&self.0, db, space, own)
    }

    fn running_agents(&self, db: &Connection, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        ExecutionRecords::running_agents(&self.0, db, id)
    }

    fn agent_states(
        &self,
        db: &Connection,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>> {
        ExecutionRecords::agent_states(&self.0, db, among)
    }

    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        ExecutionRecords::forget_executions(&self.0, tx, id)
    }

    fn forget_command_executions(&self, _: &Write<'_>, _: &SpaceId) -> Result<()> {
        anyhow::bail!("the command executions were not forgotten")
    }

    fn interrupt_executions(&self, tx: &Write<'_>) -> Result<()> {
        ExecutionRecords::interrupt_executions(&Absent, tx)
    }
}

/// The executions of the agents a test runs, none of which ran when a
/// daemon stopped.
pub(crate) struct Uninterrupted(pub(crate) Recorded);

impl ExecutionRecords for Uninterrupted {
    fn other_executions(
        &self,
        db: &Connection,
        space: Option<&SpaceId>,
        own: Option<&ExecutionId>,
    ) -> Result<Vec<(SpaceId, ExecutionId)>> {
        ExecutionRecords::other_executions(&self.0, db, space, own)
    }

    fn running_agents(&self, db: &Connection, id: &SpaceId) -> Result<Vec<ExecutionId>> {
        ExecutionRecords::running_agents(&self.0, db, id)
    }

    fn agent_states(
        &self,
        db: &Connection,
        among: &Among,
    ) -> Result<HashMap<SpaceId, Vec<ExecutionState>>> {
        ExecutionRecords::agent_states(&self.0, db, among)
    }

    fn forget_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        ExecutionRecords::forget_executions(&self.0, tx, id)
    }

    fn forget_command_executions(&self, tx: &Write<'_>, id: &SpaceId) -> Result<()> {
        ExecutionRecords::forget_command_executions(&Absent, tx, id)
    }

    fn interrupt_executions(&self, _: &Write<'_>) -> Result<()> {
        Ok(())
    }
}
