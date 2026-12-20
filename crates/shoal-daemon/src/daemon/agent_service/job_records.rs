//! The CI runner's records.
use shoal_agents::daemon::JobRecords;

use super::AgentRecords;
use shoal_ids::space_ids::SpaceId;
use std::collections::HashSet;

impl JobRecords for AgentRecords {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest> {
        shoal_runner::jobs::claims_interests().into()
    }

    fn recorded_job_spaces(&self, state: &shoal_store::State) -> HashSet<SpaceId> {
        shoal_runner::jobs::claimed_spaces(state).cloned().collect()
    }

    fn runners_registered(&self, state: &shoal_store::State) -> bool {
        shoal_runner::jobs::runners_registered(state)
    }
}
