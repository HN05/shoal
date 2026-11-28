//! A space's name. Only `shoal rename` changes it after its creation.
use crate::Spaces;
use anyhow::Result;
use rusqlite::params;
use shoal_ids::space_ids::SpaceId;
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
        let owned = id.clone();
        let previous_name = (self.store)
            .write(move |tx| store_name(tx, &owned, &name))
            .await?;
        Ok(RenamedSpace {
            space: self.space_by_id(&id).await?,
            previous_name,
        })
    }
}

/// Returns the name it replaces, read in the same transaction so a
/// concurrent rename cannot come between.
fn store_name(tx: &Write<'_>, id: &SpaceId, name: &SpaceName) -> Result<SpaceName> {
    let previous = tx.query_row("SELECT name FROM spaces WHERE id=?1", [id], |row| {
        row.get(0)
    })?;
    tx.execute("UPDATE spaces SET name=?2 WHERE id=?1", params![id, name])?;
    Ok(previous)
}

#[cfg(test)]
mod tests;
