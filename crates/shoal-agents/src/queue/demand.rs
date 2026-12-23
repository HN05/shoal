//! What each repository asks of this machine, which it reports to the hub
//! for placement to spare a machine that alone serves a repository.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use anyhow::Result;
use shoal_daemon_base::{
    events::agent_time::{self, AgentTime},
    run_usage,
};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    placement::snapshot::{DEMAND_WINDOW, Demand},
    time::UnixTime,
};
use tokio::time::Instant;

use super::store::queued_rows;
use crate::Agents;
use crate::daemon::Daemon;

/// How long a reading of how long agents ran stands. The reading goes
/// through a week of the journal for every space, and moves by at most this
/// much of that week.
const AGENT_TIME_STANDS: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct LatestAgentTime(tokio::sync::Mutex<Option<(Instant, AgentTime)>>);

impl Agents {
    async fn recent_agent_time(&self) -> Result<AgentTime> {
        let mut latest = self.agent_time.0.lock().await;
        if let Some((read_at, time)) = &*latest
            && read_at.elapsed() < AGENT_TIME_STANDS
        {
            return Ok(time.clone());
        }
        let now = UnixTime::now();
        let time = (self.store)
            .read_log(move |db| agent_time::running_since(db, now - DEMAND_WINDOW, now))
            .await?;
        *latest = Some((Instant::now(), time.clone()));
        Ok(time)
    }

    /// What each repository with any asks of this machine: how long its
    /// heavy agents ran and its CI jobs and commands took over the last
    /// [`DEMAND_WINDOW`], and its heavy agents waiting in the queue now.
    pub async fn repository_demand(
        &self,
        daemon: &dyn Daemon,
    ) -> Result<HashMap<RepositoryId, Demand>> {
        let agents = self.recent_agent_time().await?;
        let state = self.store.state();
        let runs = run_usage::busy_since(&state, UnixTime::now() - DEMAND_WINDOW);
        let queued = queued_rows(&state, &*self.records);
        let repositories: HashSet<_> = (agents.keys())
            .map(|(repository, _)| Some(repository.clone()))
            .collect();
        let light = self.light_including(daemon, repositories).await?;
        let heavy_agents = (agents.into_iter())
            .filter(|((repository, mode), _)| !light.mode(Some(repository), mode.as_ref()))
            .map(|((repository, _), ran)| (repository, ran));
        let waiting = (self
            .waiting_heavy(daemon, &queued, &light)
            .await?
            .into_iter())
        .filter_map(|entry| entry.repository.clone());
        Ok(summed(heavy_agents.chain(runs), waiting))
    }
}

/// The demand of each repository that kept this machine `busy` for the
/// times given, with a heavy agent `waiting` for each time it is named.
fn summed(
    busy: impl IntoIterator<Item = (RepositoryId, Duration)>,
    waiting: impl IntoIterator<Item = RepositoryId>,
) -> HashMap<RepositoryId, Demand> {
    let mut demand: HashMap<RepositoryId, Demand> = HashMap::new();
    for (repository, ran) in busy {
        demand.entry(repository).or_default().busy_seconds += ran.as_secs();
    }
    for repository in waiting {
        demand.entry(repository).or_default().heavy_waiting += 1;
    }
    demand
}

#[cfg(test)]
mod tests;
