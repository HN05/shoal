use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{priority::Priority, space_names::SpaceSelector};

use crate::{Leases, daemon::Daemon, time::UnixTime};

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sleeper {
    pub(crate) space: SpaceId,
    pub(crate) since: UnixTime,
    pub(crate) keeps_running: Duration,
}

impl Sleeper {
    pub(crate) fn overdue(&self, now: UnixTime) -> bool {
        now.duration_since(self.since) >= self.keeps_running
    }
}

impl Leases {
    pub(crate) async fn sleepers(
        &self,
        daemon: &dyn Daemon,
        yielding_to: Option<&SpaceId>,
    ) -> Result<Vec<Sleeper>> {
        let asleep = daemon.agents().asleep_agents().await?;
        let ranked = ranked(daemon, &asleep, yielding_to).await?;
        let mut sleepers = Vec::new();
        for id in yielding_lowest_first(ranked, &asleep, yielding_to) {
            let since = asleep[&id];
            sleepers.extend(self.sleeper(daemon, id, since).await?);
        }
        Ok(sleepers)
    }

    async fn sleeper(
        &self,
        daemon: &dyn Daemon,
        id: SpaceId,
        since: UnixTime,
    ) -> Result<Option<Sleeper>> {
        let Ok(space) = daemon.spaces().space(&SpaceSelector::id(&id)).await else {
            return Ok(None);
        };
        let config = self.config.current();
        let settings = daemon.settings().space_settings(&config, &space).await?;
        let minutes = settings.sleep.keep_leases_minutes;
        Ok(Some(Sleeper {
            space: id,
            since,
            keeps_running: Duration::from_secs(minutes.saturating_mul(60)),
        }))
    }
}

async fn ranked(
    daemon: &dyn Daemon,
    asleep: &HashMap<SpaceId, UnixTime>,
    requester: Option<&SpaceId>,
) -> Result<Vec<(SpaceId, Priority)>> {
    let mut ids: Vec<SpaceId> = asleep.keys().cloned().collect();
    ids.extend(requester.cloned());
    daemon.queue().ranked_spaces(&ids).await
}

fn yielding_lowest_first(
    ranked: Vec<(SpaceId, Priority)>,
    asleep: &HashMap<SpaceId, UnixTime>,
    requester: Option<&SpaceId>,
) -> Vec<SpaceId> {
    let ceiling = requester.and_then(|requester| {
        let ranks = ranked.iter().find(|(id, _)| id == requester);
        ranks.map(|(_, priority)| *priority)
    });
    let yields = |priority| ceiling.is_none_or(|ceiling| priority <= ceiling);
    (ranked.into_iter().rev())
        .filter(|(id, priority)| asleep.contains_key(id) && yields(*priority))
        .map(|(id, _)| id)
        .collect()
}

#[cfg(test)]
mod tests;
