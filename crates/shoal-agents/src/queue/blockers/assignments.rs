use std::collections::HashSet;

use anyhow::Result;
use shoal_daemon_base::blockers::Target;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::config::modes::ModeName;
use shoal_store::{State, Write};

use super::records;
use crate::{
    follow_ups::FollowUps,
    queue::store::record::{self, StoredQueued},
    state::QueueState,
};

pub struct Waiting {
    id: QueueEntryId,
    pub mode: Option<ModeName>,
    automatic: Vec<Vec<String>>,
}

pub fn held_spaces(state: &State) -> Vec<SpaceId> {
    record::entries(state)
        .into_iter()
        .filter_map(|entry| {
            let launch = entry.queued.launch()?;
            if launch.assignment_blockers.is_empty() {
                return None;
            }
            entry.space().cloned()
        })
        .collect()
}

pub fn waiting(state: &State, space: &SpaceId) -> Option<Waiting> {
    record::of_space(state, space)
        .into_iter()
        .find_map(|entry| {
            let launch = entry.queued.launch()?;
            (entry.state() == QueueState::Queued && !launch.entry.starts_at_once).then(|| Waiting {
                id: entry.id().clone(),
                mode: launch.entry.mode.clone(),
                automatic: launch.assignment_blockers.clone(),
            })
        })
}

impl Waiting {
    pub fn holds(&self, url: &str) -> bool {
        self.automatic.iter().flatten().any(|item| item == url)
    }

    pub fn refresh<'a>(
        self,
        tx: &Write<'_>,
        dependencies: impl Iterator<Item = &'a Vec<Target>>,
    ) -> Result<FollowUps> {
        let state = tx.state();
        let Some(entry) = record::entry(&state, &self.id) else {
            return Ok(FollowUps::default());
        };
        if entry.state() != QueueState::Queued {
            return Ok(FollowUps::default());
        }
        let blockers = records::of_entry(&state, &self.id);
        let Some(plan) = self.plan(&blockers, dependencies) else {
            return Ok(FollowUps::default());
        };
        plan.apply(tx, &self.id)
    }

    fn plan<'a, 'b>(
        &self,
        blockers: &[&'b records::StoredBlocker],
        dependencies: impl Iterator<Item = &'a Vec<Target>>,
    ) -> Option<Replacement<'a, 'b>> {
        let (remove, named): (Vec<_>, Vec<_>) = blockers
            .iter()
            .copied()
            .partition(|row| self.holds(&row.target));
        let named = named.into_iter().map(|row| row.target.as_str()).collect();
        let groups = automatic_groups(dependencies, named);
        let urls: Vec<Vec<_>> = groups
            .iter()
            .map(|group| group.iter().map(|(_, url)| url.clone()).collect())
            .collect();
        (self.automatic != urls).then_some(Replacement {
            remove,
            groups,
            urls,
        })
    }
}

struct Replacement<'a, 'b> {
    remove: Vec<&'b records::StoredBlocker>,
    groups: Vec<Vec<&'a Target>>,
    urls: Vec<Vec<String>>,
}

impl Replacement<'_, '_> {
    fn apply(self, tx: &Write<'_>, id: &QueueEntryId) -> Result<FollowUps> {
        for row in self.remove {
            records::remove(tx, row);
        }
        for (kind, url) in self.groups.into_iter().flatten() {
            records::add(tx, id, *kind, url);
        }
        record::update_queued(tx, id, |queued| {
            if let StoredQueued::Launch(launch) = queued {
                launch.assignment_blockers = self.urls;
            }
        })?;
        Ok(FollowUps::wake_queue())
    }
}

fn automatic_groups<'a>(
    dependencies: impl Iterator<Item = &'a Vec<Target>>,
    named: HashSet<&str>,
) -> Vec<Vec<&'a Target>> {
    let mut groups = Vec::new();
    for items in dependencies {
        let group: Vec<_> = items
            .iter()
            .filter(|(_, url)| !named.contains(url.as_str()))
            .collect();
        if group.is_empty() {
            return Vec::new();
        }
        groups.push(group);
    }
    groups
}

#[cfg(test)]
mod tests;
