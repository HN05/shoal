use crate::{alerting::Alerting, follow_ups::FollowUps, progress::editing::Edit};
use anyhow::{Context, Result};
use shoal_daemon_base::claims::{ClaimKind, Wanted};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use shoal_protocol::{
    events::SpaceEvent,
    model::UpdatedSpace,
    protocol::SpaceChange,
    space_names::{SpaceName, SpaceSelector},
};
use shoal_store::Write;
mod blockers;

use super::priority::{self, Ceiling};
use crate::{
    Spaces,
    daemon::{Daemon, Records},
    scope::Caller,
};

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
        let id = self.editable_space(selector).await?;
        let blockers = match self.blocker_edit(daemon, caller, &id, &change).await? {
            Some(edit) => Some((edit, self.alerting(daemon).await)),
            None => None,
        };
        let (space, follow) = self.apply_change(id, change, ceiling, blockers).await?;
        self.follow_up(daemon, follow).await?;
        let renamed = &space.space;
        let previous = (space.previous_name.as_ref()).filter(|previous| **previous != renamed.name);
        if let Some(previous) = previous {
            let places = daemon.places();
            places
                .relabel_space_session(&renamed.id, &renamed.name)
                .await;
            places
                .relabel_space_places(&renamed.id, previous, caller)
                .await;
        }
        Ok(space)
    }

    pub async fn rename_space(
        &self,
        selector: &SpaceSelector,
        name: &SpaceName,
    ) -> Result<UpdatedSpace> {
        let id = self.editable_space(selector).await?;
        let (space, follow) = self
            .apply_change(
                id,
                SpaceChange::name(name.checked()?),
                Ceiling::Unrestricted,
                None,
            )
            .await?;
        assert_eq!(follow, FollowUps::default());
        Ok(space)
    }

    async fn editable_space(&self, selector: &SpaceSelector) -> Result<SpaceId> {
        let Some(id) = self.held_space_id(selector).await? else {
            return Err(self.missing_space(selector).await);
        };
        Ok(id)
    }

    async fn apply_change(
        &self,
        id: SpaceId,
        change: SpaceChange,
        ceiling: Ceiling,
        blockers: Option<(Edit, Alerting)>,
    ) -> Result<(UpdatedSpace, FollowUps)> {
        let records = self.records.clone();
        let owner = self.root_dir_owner();
        let now = UnixTime::now();
        let editing = blockers.is_some();
        let apply = move |tx: &Write<'_>| {
            super::pooled::ensure_staying(&tx.state(), &*records, &id)?;
            let previous_name = store_change(tx, &*records, (&id, change), ceiling)?;
            let follow = match blockers {
                Some((edit, alerting)) => edit.store(tx, &*records, &alerting, &id, now)?,
                None => FollowUps::default(),
            };
            let (space, agents) =
                super::selection::recorded_space(&tx.read(), &*records, &owner, &id)?
                    .with_context(|| format!("no space {id}"))?;
            Ok((space, agents, previous_name, follow))
        };
        let (space, agents, previous_name, follow) = if editing {
            self.claims
                .write_unclaimed(Wanted::sole(ClaimKind::QueueAdmission), apply)
                .await?
        } else {
            self.store.write(apply).await?
        };
        Ok((
            UpdatedSpace {
                space: super::sessions::with_agent(space, agents),
                previous_name,
            },
            follow,
        ))
    }
}

fn store_change(
    tx: &Write<'_>,
    records: &dyn Records,
    (id, change): (&SpaceId, SpaceChange),
    ceiling: Ceiling,
) -> Result<Option<SpaceName>> {
    if let Some(priority) = change.priority {
        ceiling.given(&tx.state(), Some(priority))?;
        priority::set(tx, id, priority);
    }
    if !change.labels.is_empty() {
        crate::labels::ensure_editable(&tx.state(), id)?;
        super::record::update(tx, id, |record| change.labels.apply(&mut record.labels))?;
    }
    if !change.agent_settings.is_empty() {
        records
            .agent_settings()
            .change(tx, id, &change.agent_settings);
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
