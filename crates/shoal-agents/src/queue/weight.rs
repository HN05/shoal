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

/// `None` stands for the global config, where a space without a repository
/// resolves its mode.
#[derive(Debug, Default)]
pub struct Light {
    modes: HashMap<Option<RepositoryId>, HashSet<String>>,
    executions: HashSet<ExecutionId>,
}

impl Light {
    pub fn mode(&self, repository: Option<&RepositoryId>, mode: Option<&ModeName>) -> bool {
        let default = ModeName::DEFAULT;
        let mode = mode.unwrap_or(&default);
        (self.modes.get(&repository.cloned())).is_some_and(|light| light.contains(mode.as_str()))
    }

    #[cfg(test)]
    pub(crate) fn of_modes(repository: Option<RepositoryId>, modes: &[&str]) -> Self {
        let modes = modes.iter().map(|mode| (*mode).to_owned()).collect();
        Self {
            modes: HashMap::from([(repository, modes)]),
            executions: HashSet::new(),
        }
    }

    pub fn execution(&self, execution: &ExecutionId) -> bool {
        self.executions.contains(execution)
    }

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

    pub fn queued(&self, row: &QueuedRow) -> bool {
        row.kind != QueueKind::Job
            && self.entry(
                row.execution.as_ref(),
                row.repository.as_ref(),
                row.mode.as_ref(),
            )
    }
}

type ExecutionMode = (ExecutionId, Option<RepositoryId>, Option<ModeName>);

impl Agents {
    pub async fn light(&self, daemon: &dyn Daemon) -> Result<Light> {
        self.light_including(daemon, HashSet::new()).await
    }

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

    /// A repository whose settings do not resolve has none, so its agents wait
    /// for slots. Its config fails its commands too.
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

fn queue_repositories(state: &State) -> HashSet<Option<RepositoryId>> {
    (shoal_store::agent_queue::all(state).into_iter())
        .map(|entry| entry.repository_id.clone())
        .collect()
}
