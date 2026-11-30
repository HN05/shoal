//! The asleep agents that keep leases, and which of them yield one to a
//! request.
use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_schedule::priority::Priority;

use crate::{Leases, daemon::Daemon, time::UnixTime};

/// An asleep agent, as the leases it keeps read it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Sleeper {
    pub(crate) space: SpaceId,
    /// When its harness stopped.
    pub(crate) since: UnixTime,
    /// How long it keeps the leases that keep something running: its
    /// space's `[sleep] keep_leases_minutes`.
    pub(crate) keeps_running: Duration,
}

impl Sleeper {
    /// Whether it has slept past how long it keeps its running leases.
    pub(crate) fn overdue(&self, now: UnixTime) -> bool {
        now.duration_since(self.since) >= self.keeps_running
    }
}

impl Leases {
    /// The asleep agents, the one whose space ranks lowest in the agent
    /// queue first: every one, or with `yielding_to` those whose space's
    /// priority is no higher than that space's, which may give it a lease.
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

    /// The agent of the space `id`, asleep `since`, with how long its
    /// space's settings keep its running leases; `None` once the space is
    /// removed, which keeps nothing.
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

/// The spaces of the `asleep` agents and `requester`'s, in the order their
/// agents would start, each with its priority.
async fn ranked(
    daemon: &dyn Daemon,
    asleep: &HashMap<SpaceId, UnixTime>,
    requester: Option<&SpaceId>,
) -> Result<Vec<(SpaceId, Priority)>> {
    let mut ids: Vec<SpaceId> = asleep.keys().cloned().collect();
    ids.extend(requester.cloned());
    daemon.queue().ranked_spaces(&ids).await
}

/// The spaces of `ranked` whose agent is `asleep` and may yield to
/// `requester`, lowest-ranked first: every one without a requester, else
/// those whose priority is no higher than the requester's.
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
