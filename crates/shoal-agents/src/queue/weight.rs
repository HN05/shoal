//! Which agents are light, by their mode's `weight`, in a workspace or a chat
//! alike.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_store::State;

use super::pooled::PooledOffer;
use super::state::WaitingOneShot;
use super::store::QueuedRow;
use crate::Agents;
use crate::config::modes::ModeName;
use crate::config::modes::Weight;
use crate::daemon::Daemon;
use crate::execution::recovery::{SavedEntry, SavedValue};
use crate::state::QueueKind;
use shoal_ids::{execution_ids::ExecutionId, repository_ids::RepositoryId, space_ids::SpaceId};

/// The light modes of the repositories asked about, under `None` those of
/// the global config, where a chat without a repository resolves its mode,
/// and the tracked agents that run in one.
#[derive(Debug, Default)]
pub struct Light {
    modes: HashMap<Option<RepositoryId>, HashSet<String>>,
    executions: HashSet<ExecutionId>,
}

impl Light {
    /// Whether an agent of `mode`, the default mode without one, is light
    /// in `repository`, or in a chat without one.
    pub fn mode(&self, repository: Option<&RepositoryId>, mode: Option<&ModeName>) -> bool {
        let default = ModeName::DEFAULT;
        let mode = mode.unwrap_or(&default);
        (self.modes.get(&repository.cloned())).is_some_and(|light| light.contains(mode.as_str()))
    }

    /// The light `modes` of `repository`, as a test configures them.
    #[cfg(test)]
    pub(crate) fn of_modes(repository: Option<RepositoryId>, modes: &[&str]) -> Self {
        let modes = modes.iter().map(|mode| (*mode).to_owned()).collect();
        Self {
            modes: HashMap::from([(repository, modes)]),
            executions: HashSet::new(),
        }
    }

    /// Whether the tracked agent of `execution` is light.
    pub fn execution(&self, execution: &ExecutionId) -> bool {
        self.executions.contains(execution)
    }

    /// Whether a queue entry starts a light agent: a restore one of the
    /// light agent of its `execution`, a launch one of a light `mode` in
    /// `repository`.
    pub fn entry(
        &self,
        execution: Option<&ExecutionId>,
        repository: Option<&RepositoryId>,
        mode: Option<&ModeName>,
    ) -> bool {
        match execution {
            Some(execution) => self.execution(execution),
            None => self.mode(repository, mode),
        }
    }

    /// Whether the waiting queue `row` starts a light agent; a CI job's
    /// starts none.
    pub fn queued(&self, row: &QueuedRow) -> bool {
        row.kind != QueueKind::Job
            && self.entry(
                row.execution.as_ref(),
                row.repository.as_ref(),
                row.mode.as_ref(),
            )
    }
}

/// A space's agent's execution with its space's repository, none for a
/// chat without one, and the mode it started in.
type ExecutionMode = (ExecutionId, Option<RepositoryId>, Option<ModeName>);

impl Agents {
    /// Which agents are light now: the modes of every repository with an
    /// agent or a queue entry, and of the global config when a chat without
    /// a repository has one, and the agents of every space in a light one,
    /// whether they run or, stopped, wait for their restore.
    pub async fn light(&self, daemon: &dyn Daemon) -> Result<Light> {
        self.light_including(daemon, HashSet::new()).await
    }

    /// Which agents are light for an admission pass over the `queued`
    /// entries, the waiting `oneshots` and the `pooled` offers; none read
    /// while nothing waits.
    pub(super) async fn pass_light(
        &self,
        daemon: &dyn Daemon,
        (queued, oneshots): (&[QueuedRow], &[WaitingOneShot]),
        pooled: &[PooledOffer],
    ) -> Result<Light> {
        let starts: HashSet<Option<RepositoryId>> = (pooled.iter())
            .filter(|offer| offer.job.is_none())
            .map(|offer| offer.repository.clone())
            .collect();
        if queued.is_empty() && oneshots.is_empty() && starts.is_empty() {
            return Ok(Light::default());
        }
        self.light_including(daemon, starts).await
    }

    /// Which agents are light now, as [`Self::light`] says, with the light
    /// modes of `repositories` too.
    pub async fn light_including(
        &self,
        daemon: &dyn Daemon,
        mut repositories: HashSet<Option<RepositoryId>>,
    ) -> Result<Light> {
        let state = self.store.state();
        let spaces: Vec<_> = (shoal_store::spaces::all_facts(&state).into_iter())
            .map(|space| (space.id, space.repository))
            .collect();
        let mut executions = execution_modes(&state, &spaces)?;
        let queued = queue_repositories(&state);
        let saved = crate::saved_agents::rows::by_space(&state);
        executions.extend(self.stopped_modes(&spaces, &saved, &executions));
        repositories.extend(queued);
        repositories.extend(
            executions
                .iter()
                .map(|(_, repository, _)| repository.clone()),
        );
        let mut light = Light {
            modes: self.light_modes(daemon, repositories).await,
            executions: HashSet::new(),
        };
        for (execution, repository, mode) in executions {
            if light.mode(repository.as_ref(), mode.as_ref()) {
                light.executions.insert(execution);
            }
        }
        Ok(light)
    }

    /// The stopped agents `saved` lists of `spaces` that `executions` leaves
    /// out, each with its repository and the mode its saved record keeps.
    fn stopped_modes(
        &self,
        spaces: &[(SpaceId, Option<RepositoryId>)],
        saved: &HashMap<SpaceId, Vec<SavedEntry>>,
        executions: &[ExecutionMode],
    ) -> Vec<ExecutionMode> {
        let known: HashSet<&ExecutionId> = executions.iter().map(|(id, ..)| id).collect();
        let mut stopped = Vec::new();
        for (space, repository) in spaces {
            let entries = saved.get(space).map_or(&[][..], Vec::as_slice);
            for entry in entries {
                let SavedValue::Stopped(record) = &entry.value else {
                    continue;
                };
                if !known.contains(&entry.execution) {
                    let mode = Some(record.mode.clone());
                    stopped.push((entry.execution.clone(), repository.clone(), mode));
                }
            }
        }
        stopped
    }

    /// The settings of `repository`, or the global config's without one,
    /// which a chat without a repository runs under.
    pub(super) async fn settings_of(
        &self,
        daemon: &dyn Daemon,
        repository: Option<&RepositoryId>,
    ) -> Result<crate::config::Effective> {
        match repository {
            Some(id) => daemon.settings().repository_settings(id).await,
            None => self.config.current().resolve(&Default::default()),
        }
    }

    /// The light modes of each of `repositories`, `None` standing for the
    /// global config. A repository whose settings do not resolve has none, so
    /// its agents wait for slots; its config fails its commands too.
    async fn light_modes(
        &self,
        daemon: &dyn Daemon,
        repositories: HashSet<Option<RepositoryId>>,
    ) -> HashMap<Option<RepositoryId>, HashSet<String>> {
        let mut light = HashMap::new();
        for repository in repositories {
            let Ok(settings) = self.settings_of(daemon, repository.as_ref()).await else {
                continue;
            };
            let modes = (settings.modes.iter())
                .filter(|(_, mode)| mode.weight == Weight::Light)
                .map(|(name, _)| name.clone())
                .collect();
            light.insert(repository, modes);
        }
        light
    }
}

/// The agent's execution of each of `spaces`, given with their
/// repositories, with its space's repository and mode.
fn execution_modes(
    state: &State,
    spaces: &[(SpaceId, Option<RepositoryId>)],
) -> Result<Vec<ExecutionMode>> {
    let repositories: HashMap<_, _> = spaces.iter().cloned().collect();
    Ok((crate::executions::agent_executions(state)?.into_iter())
        .filter_map(|execution| {
            let repository = repositories.get(&execution.space_id)?.clone();
            Some((execution.id, repository, execution.mode))
        })
        .collect())
}

/// The repositories with a queue entry, `None` for an entry of a chat
/// without one.
fn queue_repositories(state: &State) -> HashSet<Option<RepositoryId>> {
    (shoal_store::agent_queue::all(state).into_iter())
        .map(|entry| entry.repository_id.clone())
        .collect()
}
