//! The CI runner's records.
use shoal_agents::daemon::JobRecords;

use super::AgentRecords;
use shoal_ids::space_ids::SpaceId;
use std::collections::HashSet;

impl JobRecords for AgentRecords {
    fn recorded_job_workspaces(&self, state: &shoal_store::State) -> HashSet<SpaceId> {
        shoal_runner::jobs::claimed_workspaces(state)
            .cloned()
            .collect()
    }

    fn runners_registered(&self, state: &shoal_store::State) -> bool {
        shoal_runner::jobs::runners_registered(state)
    }
}
