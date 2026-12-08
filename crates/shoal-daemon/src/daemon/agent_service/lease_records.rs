use shoal_agents::daemon::LeaseRecords;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::PortReservation;
use shoal_store::State;

use super::AgentRecords;

impl LeaseRecords for AgentRecords {
    fn workspace_ports(&self, state: &State, id: &SpaceId) -> Vec<PortReservation> {
        shoal_leases::ports::records::ports(state, Some(id))
    }
}
