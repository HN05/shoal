use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    events::SpaceEvent,
    model::UpdatedSpace,
    protocol::SpaceChange,
    space_names::{SpaceName, SpaceSelector},
};
use shoal_store::Write;

use super::priority::{self, Ceiling};
use crate::{Spaces, daemon::Daemon, scope::Caller};

impl Spaces {
    pub async fn set_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        change: SpaceChange,
    ) -> Result<UpdatedSpace> {
        let change = change.checked()?;
        let ceiling = match change.priority {
            Some(_) => Ceiling::of(daemon, caller).await?,
            None => Ceiling::Unrestricted,
        };
        self.apply_change(selector, change, ceiling).await
    }

    #[cfg(any(test, feature = "test-support"))]
    pub async fn rename_space(
        &self,
        selector: &SpaceSelector,
        name: &SpaceName,
    ) -> Result<UpdatedSpace> {
        self.apply_change(
            selector,
            SpaceChange::name(name.checked()?),
            Ceiling::Unrestricted,
        )
        .await
    }

    async fn apply_change(
        &self,
        selector: &SpaceSelector,
        change: SpaceChange,
        ceiling: Ceiling,
    ) -> Result<UpdatedSpace> {
        let Some(id) = self.held_space_id(selector).await? else {
            return Err(self.missing_space(selector).await);
        };
        let records = self.records.clone();
        let owner = self.root_dir_owner();
        let (space, agents, previous_name) = self
            .store
            .write(move |tx| {
                super::pooled::ensure_staying(&tx.state(), &*records, &id)?;
                let previous_name = store_change(tx, &id, change, ceiling)?;
                let (space, agents) =
                    super::selection::recorded_space(&tx.read(), &*records, &owner, &id)?
                        .with_context(|| format!("no space {id}"))?;
                Ok((space, agents, previous_name))
            })
            .await?;
        Ok(UpdatedSpace {
            space: super::sessions::with_agent(space, agents),
            previous_name,
        })
    }
}

fn store_change(
    tx: &Write<'_>,
    id: &SpaceId,
    change: SpaceChange,
    ceiling: Ceiling,
) -> Result<Option<SpaceName>> {
    if let Some(priority) = change.priority {
        ceiling.given(&tx.state(), Some(priority))?;
        priority::set(tx, id, priority);
    }
    change
        .name
        .map(|name| store_name(tx, id, &name))
        .transpose()
}

fn store_name(tx: &Write<'_>, id: &SpaceId, name: &SpaceName) -> Result<SpaceName> {
    let previous = super::record::update(tx, id, |stored| stored.name = name.clone())?.name;
    if previous != *name {
        shoal_store::journal::append(tx, id, SpaceEvent::Renamed)?;
    }
    Ok(previous)
}

#[cfg(test)]
mod tests;
