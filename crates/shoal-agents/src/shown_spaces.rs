use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::Agents;

impl Agents {
    pub fn shown_space(&self, id: &SpaceId) -> SpaceSelector {
        shoal_store::spaces::shown(&self.store.state(), id)
    }
}
