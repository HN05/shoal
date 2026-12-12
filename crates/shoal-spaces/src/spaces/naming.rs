//! A space's name. Only `shoal rename` changes it after its creation.
use crate::Spaces;
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::events::SpaceEvent;
use shoal_store::Write;

use crate::model::RenamedSpace;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

impl Spaces {
    /// Also returns the name it had before, which its places may still show.
    pub async fn rename_space(
        &self,
        selector: &SpaceSelector,
        name: &SpaceName,
    ) -> Result<RenamedSpace> {
        // A request's name reads as sent, so the rule applies here.
        let name = SpaceName::parse(name)?;
        let id = self.space(selector).await?.id.clone();
        let (owned, records) = (id.clone(), self.records.clone());
        let previous_name = (self.store)
            .write(move |tx| {
                super::pooled::ensure_staying(&tx.state(), &*records, &owned)?;
                store_name(tx, &owned, &name)
            })
            .await?;
        Ok(RenamedSpace {
            space: self.space_by_id(&id).await?,
            previous_name,
        })
    }
}

/// Returns the name it replaces, read in the same transaction so a
/// concurrent rename cannot come between, and journals a change of name.
fn store_name(tx: &Write<'_>, id: &SpaceId, name: &SpaceName) -> Result<SpaceName> {
    let previous = super::record::update(tx, id, |stored| stored.name = name.clone())?.name;
    if previous != *name {
        shoal_store::journal::append(tx, id, SpaceEvent::Renamed)?;
    }
    Ok(previous)
}

#[cfg(test)]
mod tests;
