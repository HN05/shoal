use std::collections::HashMap;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::directory::{Claimed, Listed, SpacesAway};
use shoal_protocol::space_names::SpaceSelector;
use tokio::sync::OnceCell;

use super::Progress;
use crate::daemon::Daemon;

#[derive(Debug, Clone, Default)]
pub struct SpacesElsewhere(HashMap<String, SpaceId>);

impl SpacesElsewhere {
    pub(super) fn insert(&mut self, selector: String, id: SpaceId) {
        self.0.insert(selector, id);
    }

    pub(super) fn get(&self, selector: &str) -> Option<&SpaceId> {
        self.0.get(selector)
    }
}

/// Read at most once, and only once a blocker names a space this machine does
/// not hold.
pub(super) struct Directory<'a> {
    daemon: &'a dyn Daemon,
    read: OnceCell<Option<SpacesAway>>,
}

pub(super) enum Found<'a> {
    Listed(&'a Listed),
    Claimed(&'a Claimed),
    Nowhere,
    Transferring,
    CompletedRemoval,
}

impl Found<'_> {
    pub(super) fn listed(&self) -> Option<&Listed> {
        match self {
            Self::Listed(listed) => Some(listed),
            Self::Claimed(_) | Self::Transferring | Self::Nowhere | Self::CompletedRemoval => None,
        }
    }

    pub(super) fn id(&self) -> Option<&SpaceId> {
        match self {
            Self::Listed(listed) => Some(&listed.space.id),
            Self::Claimed(claimed) => Some(&claimed.space),
            Self::Transferring | Self::Nowhere | Self::CompletedRemoval => None,
        }
    }
}

impl<'a> Directory<'a> {
    pub(super) fn new(daemon: &'a dyn Daemon) -> Self {
        Self {
            daemon,
            read: OnceCell::new(),
        }
    }

    pub(super) async fn blocker(
        &self,
        spaces: &dyn crate::daemon::SpaceRecords,
        state: &shoal_store::State,
        id: &SpaceId,
    ) -> Result<Found<'_>> {
        let found = self.find(&SpaceSelector::id(id)).await?;
        if !matches!(found, Found::Nowhere) {
            return Ok(found);
        }
        if !spaces.removal_settled(state, id) {
            return Ok(Found::Transferring);
        }
        if matches!(self.read.get(), Some(None))
            && shoal_store::removed_spaces::completed(state, id)
        {
            return Ok(Found::CompletedRemoval);
        }
        Ok(found)
    }

    pub(super) async fn find(&self, selector: &SpaceSelector) -> Result<Found<'_>> {
        let read = (self.read)
            .get_or_try_init(|| self.daemon.elsewhere().spaces_elsewhere())
            .await?;
        let Some(away) = read else {
            return Ok(Found::Nowhere);
        };
        let listed = (away.listed.iter())
            .find(|listed| selector.selects(&listed.space.id, listed.space.number));
        let claimed = || {
            away.claimed
                .iter()
                .find(|claimed| claimed.selected_by(selector))
        };
        Ok(match (listed, claimed()) {
            (Some(listed), _) => Found::Listed(listed),
            (None, _)
                if selector
                    .given_id()
                    .is_some_and(|id| away.completed.contains(id)) =>
            {
                Found::CompletedRemoval
            }
            (None, Some(claimed)) => Found::Claimed(claimed),
            (None, None) => Found::Nowhere,
        })
    }
}

/// One in the hub's pool, whose start has done nothing yet, and one that
/// another machine claimed both wait.
pub(super) fn progress(id: &SpaceId, found: Result<Found<'_>>) -> Progress {
    let listed = match found {
        Err(_) | Ok(Found::Transferring | Found::Claimed(_)) => {
            return Progress::Waiting(id.to_string());
        }
        Ok(Found::Nowhere) => return Progress::Removed(id.to_string()),
        Ok(Found::CompletedRemoval) => return Progress::Complete,
        Ok(Found::Listed(listed)) => &listed.space,
    };
    let name = listed.name.to_string();
    let done = (listed.space_state.as_ref()).is_some_and(|state| state.work.done.is_some());
    match done && !listed.pooled {
        true => Progress::Done(name),
        false => Progress::Waiting(name),
    }
}

#[cfg(test)]
pub(crate) mod tests;
