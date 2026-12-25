use std::collections::HashMap;
use std::sync::Mutex;
use std::time::Duration;

use anyhow::Result;
use shoal_core::agent_tiers::{AgentChoice, Standing, avoidable_parent, launch_profile};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::agent_tiers::SpaceAgentSettings;
use shoal_store::State;

use super::store::QueuedRow;
use super::store::record::{self, StoredQueued};
use crate::Agents;
use crate::config::Effective;
use crate::config::modes::ModeName;
use crate::daemon::Daemon;
use crate::state::{QueueKind, QueueState};
use crate::time::UnixTime;

/// A start's failure does not say whether the profile caused it, so the profile
/// gets another try after this delay.
pub const FAILED_PROFILE_RETRY: Duration = Duration::from_secs(10 * 60);

#[derive(Default)]
pub struct FailedProfiles(Mutex<HashMap<Agent, UnixTime>>);

impl FailedProfiles {
    pub fn launched(&self, agent: &Agent, failed_at: Option<UnixTime>) {
        let mut profiles = self.0.lock().unwrap();
        match failed_at {
            Some(at) => profiles.insert(agent.clone(), at),
            None => profiles.remove(agent),
        };
    }

    pub(crate) fn failed(&self, agent: &Agent, now: UnixTime) -> bool {
        let profiles = self.0.lock().unwrap();
        (profiles.get(agent)).is_some_and(|at| now < *at + FAILED_PROFILE_RETRY)
    }
}

struct Ranked {
    entry: QueueEntryId,
    repository: Option<RepositoryId>,
    mode: ModeName,
    agent: Agent,
    own: SpaceAgentSettings,
    space: Option<SpaceId>,
    model: Option<String>,
    /// It forks a session, or names a model, which only its agent's harness
    /// takes.
    keeps_harness: bool,
    row: usize,
}

impl Agents {
    /// A launch whose space has no available profile keeps its own, which the
    /// limit that holds it names.
    pub(super) async fn choose_profiles(
        &self,
        daemon: &dyn Daemon,
        rows: &mut [QueuedRow],
    ) -> Result<()> {
        let state = self.store.state();
        let ranked = ranked_launches(&state, rows);
        if ranked.is_empty() {
            return Ok(());
        }
        let mut read = HashMap::new();
        let mut parents = HashMap::new();
        for launch in &ranked {
            self.cached_settings(daemon, &mut read, &launch.repository)
                .await;
            if let Some(space) = &launch.space
                && let Some(agent) = self.agent_above(daemon, space).await?
            {
                parents.insert(space.clone(), agent);
            }
        }
        let now = UnixTime::now();
        let profile = |launch: &Ranked, running: &HashMap<Agent, usize>| {
            let settings = read.get(&launch.repository)?.as_ref()?;
            let parent = (launch.space.as_ref()).and_then(|space| parents.get(space));
            self.profile_for(settings, (launch, parent), running, now)
        };
        let chosen = assign(&ranked, running_profiles(&state), profile);
        for (launch, agent) in &chosen {
            rows[launch.row].agent = agent.clone();
        }
        let chosen = (chosen.into_iter())
            .map(|(launch, agent)| (launch.entry.clone(), agent))
            .collect();
        self.record_profiles(chosen).await
    }

    pub(crate) async fn agent_above(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
    ) -> Result<Option<Agent>> {
        let parent = shoal_store::parent_records::link(&self.store.state(), id)
            .and_then(|link| link.parent_id.clone().unless_root());
        match parent {
            Some(parent) => daemon.spaces().agent_of(&parent).await,
            None => Ok(None),
        }
    }

    fn profile_for(
        &self,
        settings: &Effective,
        (launch, parent): (&Ranked, Option<&Agent>),
        running: &HashMap<Agent, usize>,
        now: UnixTime,
    ) -> Option<Agent> {
        let parent = avoidable_parent(parent, launch.model.as_deref());
        let choice = settings.agent_choice(&launch.mode, &launch.own, parent);
        let harness = |agent: &Agent| settings.harness(agent).map(str::to_owned);
        let available = |agent: &Agent| {
            shoal_core::agents::ensure_known(agent, settings).is_ok()
                && !self.failed_profiles.failed(agent, now)
                && !self.usage_limited(settings, (agent, launch.model.clone()), now)
        };
        ranked_profile(&choice, launch, &harness, &available, running)
    }

    async fn cached_settings<'a>(
        &self,
        daemon: &dyn Daemon,
        cache: &'a mut HashMap<Option<RepositoryId>, Option<Effective>>,
        repository: &Option<RepositoryId>,
    ) -> Option<&'a Effective> {
        if !cache.contains_key(repository) {
            let settings = self.settings_of(daemon, repository.as_ref()).await;
            cache.insert(repository.clone(), settings.ok());
        }
        cache.get(repository)?.as_ref()
    }

    async fn record_profiles(&self, chosen: Vec<(QueueEntryId, Agent)>) -> Result<()> {
        if chosen.is_empty() {
            return Ok(());
        }
        (self.store)
            .write(move |tx| {
                for (entry, agent) in &chosen {
                    let waiting = record::entry(&tx.state(), entry)
                        .is_some_and(|entry| entry.state() == QueueState::Queued);
                    if waiting {
                        record::update(tx, entry, |stored| stored.agent = agent.clone())?;
                    }
                }
                Ok(())
            })
            .await
    }
}

/// Counts the launches assigned before each among its profile's running agents.
fn assign(
    ranked: &[Ranked],
    mut running: HashMap<Agent, usize>,
    profile: impl Fn(&Ranked, &HashMap<Agent, usize>) -> Option<Agent>,
) -> Vec<(&Ranked, Agent)> {
    let mut chosen = Vec::new();
    for launch in ranked {
        let agent = profile(launch, &running).unwrap_or_else(|| launch.agent.clone());
        *running.entry(agent.clone()).or_default() += 1;
        if agent != launch.agent {
            chosen.push((launch, agent));
        }
    }
    chosen
}

fn ranked_profile(
    choice: &AgentChoice,
    launch: &Ranked,
    harness: &dyn Fn(&Agent) -> Option<String>,
    available: &dyn Fn(&Agent) -> bool,
    running: &HashMap<Agent, usize>,
) -> Option<Agent> {
    let own = harness(&launch.agent);
    let fits = |agent: &Agent| (!launch.keeps_harness || harness(agent) == own) && available(agent);
    let running = |agent: &Agent| running.get(agent).copied().unwrap_or(0);
    let standing = Standing {
        available: &fits,
        running: &running,
    };
    launch_profile(choice, &standing)
}

fn ranked_launches(state: &State, rows: &[QueuedRow]) -> Vec<Ranked> {
    (rows.iter().enumerate())
        .filter(|(_, row)| row.kind == QueueKind::Launch)
        .filter_map(|(index, row)| {
            let entry = record::entry(state, &row.id)?;
            let StoredQueued::Launch(launch) = &entry.queued else {
                return None;
            };
            let plan = &launch.plan;
            if !plan.ranked() {
                return None;
            }
            let space = (row.workspace.as_ref())
                .map(|space| crate::agent_settings::get(state, space))
                .unwrap_or_default();
            Some(Ranked {
                entry: row.id.clone(),
                repository: row.repository.clone(),
                mode: (row.mode.clone()).unwrap_or(ModeName::DEFAULT),
                agent: row.agent.clone(),
                own: plan.agent_settings().clone().over(space),
                space: row.workspace.clone(),
                model: row.model.clone(),
                keeps_harness: plan.forks() || plan.model().is_some(),
                row: index,
            })
        })
        .collect()
}

fn running_profiles(state: &State) -> HashMap<Agent, usize> {
    let running = (crate::executions::records::connected(state).into_iter())
        .filter_map(|id| crate::executions::execution_agent(state, &id));
    let starting = (record::entries(state).into_iter())
        .filter(|entry| entry.state() == QueueState::Starting)
        .map(|entry| entry.queued.entry().agent.clone());
    let mut counts = HashMap::new();
    for agent in running.chain(starting) {
        *counts.entry(agent).or_default() += 1;
    }
    counts
}

#[cfg(test)]
mod tests;
