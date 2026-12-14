use super::retention::{Deletion, deletion, deletions};
use crate::{State, Write};
use anyhow::Result;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::time::UnixTime;
use std::{sync::Arc, time::Duration};

#[derive(Clone)]
pub struct Expired {
    selected: Arc<State>,
    id: SpaceId,
    expires_at: UnixTime,
}

pub enum Pruned {
    Changed(SpaceId),
    Finished(SpaceId),
    Stale,
}

pub struct Candidate<'a> {
    state: &'a Arc<State>,
    deletion: &'a Deletion,
}

pub fn candidates(state: &Arc<State>, now: UnixTime) -> impl Iterator<Item = Candidate<'_>> {
    deletions(state)
        .filter(move |removed| eligible(state, &removed.space_id, now))
        .map(|deletion| Candidate { state, deletion })
}

impl Candidate<'_> {
    pub fn repository(&self) -> Option<&RepositoryId> {
        registered(self.state, self.deletion)
    }

    pub fn expired(self, period: Duration, now: UnixTime) -> Option<Expired> {
        let expires_at = self.deletion.removed_at + period;
        (expires_at <= now).then(|| Expired {
            expires_at,
            selected: self.state.clone(),
            id: self.deletion.space_id.clone(),
        })
    }
}

fn registered<'a>(state: &State, deletion: &'a Deletion) -> Option<&'a RepositoryId> {
    deletion
        .repository_id
        .as_ref()
        .filter(|id| crate::repositories::repository_state(state, id).is_some())
}

fn eligible(state: &State, id: &SpaceId, now: UnixTime) -> bool {
    !crate::spaces::exists(state, id)
        && !crate::removed_spaces::is_removed(state, id)
        && crate::space_files::removed_files(state, id).is_none_or(|files| files.expires_at <= now)
        // A failed file cleanup will journal its removals on retry.
        && !crate::space_files::has_files(state, id)
}

impl Expired {
    fn still_expired(&self, state: &State, now: UnixTime) -> bool {
        let Some(selected) = deletion(&self.selected, &self.id) else {
            return false;
        };
        let Some(current) = deletion(state, &self.id) else {
            return false;
        };
        // Live snapshots share unchanged records. Two deletions can have the same second.
        now >= self.expires_at
            && std::ptr::eq(selected, current)
            && registered(&self.selected, selected) == registered(state, current)
            && eligible(state, &self.id, now)
    }

    pub fn forget_batch(self, tx: &Write<'_>, now: UnixTime) -> Result<Pruned> {
        if !self.still_expired(&tx.state(), now) {
            return Ok(Pruned::Stale);
        }
        if super::pruning::forget_space(tx, &self.id)? {
            return Ok(Pruned::Changed(self.id));
        }
        super::bound::forget_reached(tx, &self.id);
        super::retention::clear(tx, &self.id);
        Ok(Pruned::Finished(self.id))
    }
}

#[cfg(test)]
mod tests;
