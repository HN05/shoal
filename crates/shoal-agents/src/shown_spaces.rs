//! What the agents' messages tell people to select a space by, as
//! [Numbers](../../../docs/design/spaces.md#numbers) says.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::Agents;

impl Agents {
    /// What a message selects the space `id` by: its number while it
    /// exists, else its ID.
    pub fn shown_space(&self, id: &SpaceId) -> SpaceSelector {
        shoal_store::spaces::shown(&self.store.state(), id)
    }
}
