//! The reviews reviewers write.
use shoal_agents::daemon::ReviewRecords;

use super::AgentRecords;
use shoal_ids::space_ids::SpaceId;
use shoal_store::State;

impl ReviewRecords for AgentRecords {
    fn continue_message(&self, state: &State, id: &SpaceId) -> Option<String> {
        shoal_reviews::store::continue_message(state, id)
    }
}
