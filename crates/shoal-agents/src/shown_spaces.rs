//! What the agents' messages tell people to select a space by, as
//! [Numbers](../../../docs/design/spaces.md#numbers) says.
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

use crate::Agents;
use crate::log;

impl Agents {
    /// What a message selects the space `id` by: its number while it
    /// exists, else its ID, which a store it cannot read leaves it.
    pub async fn shown_space(&self, id: &SpaceId) -> SpaceSelector {
        let owned = id.to_owned();
        let shown = (self.store).read(move |db| shoal_store::spaces::shown(db, &owned));
        shown.await.unwrap_or_else(|error| {
            log!("space {id} unread for a message, which names its ID: {error:#}");
            SpaceSelector::id(id)
        })
    }
}
