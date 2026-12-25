use std::collections::BTreeMap;
use std::ops::Deref;
use std::path::Path;

use shoal_protocol::space_names::SpaceName;
use std::sync::{Arc, OnceLock};

use anyhow::{Context as _, Result};
use shoal_daemon_base::config_state::ConfigState;
use shoal_daemon_base::gates::Gates;
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::repository_ids::RepositoryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::agent::Agent;
use shoal_protocol::model::{Repository, RunningAgent, Space};
use shoal_protocol::paths::Paths;

use crate::Spaces;
use crate::config::repo::ConfigLayers;
use crate::removing::Removing;
use crate::repository::Selector;
use crate::store::Store;

#[derive(Clone)]
pub(crate) struct Recorded(pub(super) Arc<State>);

pub(crate) struct State {
    pub(super) store: Store,
    pub(super) paths: Paths,
    pub(super) config: Arc<ConfigState>,
    pub(super) gates: Arc<Gates>,
    pub(super) claims: Arc<shoal_daemon_base::claims::Claims>,
    pub(super) agents: Arc<RunningAgents>,
    pub(super) connections: tokio::sync::Mutex<()>,
    pub(super) closed_places: Arc<std::sync::Mutex<Vec<SpaceId>>>,
    pub(super) relabelled_sessions: Arc<std::sync::Mutex<Vec<(SpaceId, SpaceName)>>>,
    pub(super) relabelled_places: Arc<std::sync::Mutex<Vec<(SpaceId, SpaceName)>>>,
    pub(super) sessions: std::sync::Mutex<
        std::collections::HashMap<
            ExecutionId,
            (SpaceId, shoal_ids::agent_session_ids::AgentSessionId),
        >,
    >,
    pub(super) saved: std::sync::Mutex<
        std::collections::HashMap<SpaceId, Vec<shoal_core::execution::recovery::SavedEntry>>,
    >,
    /// The agent settings each space has of its own.
    pub(super) agent_settings: std::sync::Mutex<
        std::collections::HashMap<SpaceId, shoal_protocol::agent_tiers::SpaceAgentSettings>,
    >,
    pub(super) removing: Removing,
    pub(super) spaces: OnceLock<std::sync::Weak<Spaces>>,
}

impl Deref for Recorded {
    type Target = State;

    fn deref(&self) -> &State {
        &self.0
    }
}

impl Recorded {
    pub(super) fn spaces(&self) -> Arc<Spaces> {
        self.spaces
            .get()
            .and_then(std::sync::Weak::upgrade)
            .unwrap()
    }

    pub(super) async fn register(&self, path: &Path) -> Result<Repository> {
        let path = std::fs::canonicalize(path)?;
        let name = path.file_name().context("a named checkout")?;
        let repository = Repository {
            id: RepositoryId::generate(),
            number: 1.into(),
            path: path.clone(),
            source: path.display().to_string(),
            last_used: 1,
            name: Some(name.to_string_lossy().into_owned()),
            workspaces_dir: std::fs::canonicalize(&self.paths.home)?
                .join("shoal")
                .join(name),
            contribution: false,
            shared_url: None,
            origin: crate::git::origin_url(&path).await?,
        };
        std::fs::create_dir_all(&repository.workspaces_dir)?;
        let recorded = repository.clone();
        (self.store)
            .write(move |tx| shoal_store::test_support::seeds::repository(tx, &recorded))
            .await?;
        Ok(repository)
    }

    pub(crate) async fn read_origins(&self) -> Result<()> {
        for repository in shoal_store::repositories(&self.store.state()) {
            self.record_origin(&repository.id).await?;
        }
        Ok(())
    }

    pub(super) async fn record_origin(&self, id: &RepositoryId) -> Result<()> {
        let repository = self.find_repository(Selector::from(id)).await?;
        let origin = crate::git::origin_url(&repository.path).await?;
        let id = id.clone();
        (self.store)
            .write(move |tx| shoal_store::test_support::seeds::repository_origin(tx, &id, origin))
            .await
    }

    pub(super) async fn find_repository(
        &self,
        selector: impl Into<Selector>,
    ) -> Result<Repository> {
        let repositories = shoal_store::repositories(&self.store.state());
        Ok(
            crate::repository::select(&repositories, selector, &shoal_git::origins())
                .await?
                .clone(),
        )
    }

    pub(super) async fn layers(
        &self,
        repository: Option<&RepositoryId>,
        worktree: Option<&Path>,
    ) -> Result<ConfigLayers> {
        let (worktree_file, worktree_template_files) = match worktree {
            Some(path) => crate::config::repo::load(path)?,
            None => Default::default(),
        };
        let (local_config, local_template_files) = match repository {
            Some(id) => {
                let repository = self.find_repository(Selector::from(id)).await?;
                crate::config::repo::load_local(&repository.workspaces_dir)?
            }
            None => Default::default(),
        };
        Ok(ConfigLayers {
            worktree_file,
            local_config,
            worktree_template_files,
            local_template_files,
            ..ConfigLayers::default()
        })
    }

    pub(super) async fn space_layers(
        &self,
        space: &Space,
        repository: Option<&RepositoryId>,
    ) -> Result<ConfigLayers> {
        let repository = repository.or(space.repository_id());
        let worktree = match space.worktree() {
            Some(worktree) => Some(worktree.path.clone()),
            None => match repository {
                Some(id) => Some(self.find_repository(Selector::from(id)).await?.path),
                None => None,
            },
        };
        self.layers(repository, worktree.as_deref()).await
    }
}

#[derive(Default)]
pub(crate) struct RunningAgents(std::sync::Mutex<BTreeMap<ExecutionId, Ran>>);

#[derive(Clone)]
pub(super) struct Ran {
    pub(super) space: SpaceId,
    pub(super) agent: Agent,
    state: Option<shoal_protocol::state::AgentState>,
}

impl RunningAgents {
    pub(super) fn start(&self, execution: &ExecutionId, space: &SpaceId, agent: Agent) {
        let ran = Ran {
            space: space.clone(),
            agent,
            state: None,
        };
        self.0.lock().unwrap().insert(execution.clone(), ran);
    }

    pub(super) fn end(&self, execution: &ExecutionId) {
        self.0.lock().unwrap().remove(execution);
    }

    pub(super) fn report(&self, space: &SpaceId, state: shoal_protocol::state::AgentState) {
        let mut ran = self.0.lock().unwrap();
        for ran in (ran.values_mut()).filter(|ran| ran.space == *space) {
            ran.state = Some(state);
        }
    }

    pub(super) fn executions(&self, space: Option<&SpaceId>) -> Vec<(SpaceId, ExecutionId)> {
        let ran = self.0.lock().unwrap();
        (ran.iter())
            .filter(|(_, ran)| space.is_none_or(|space| ran.space == *space))
            .map(|(execution, ran)| (ran.space.clone(), execution.clone()))
            .collect()
    }

    pub(super) fn running(&self) -> Vec<RunningAgent> {
        let ran = self.0.lock().unwrap();
        (ran.iter())
            .map(|(execution, ran)| RunningAgent {
                execution: execution.clone(),
                space_id: ran.space.clone(),
                agent: Some(ran.agent.clone()),
                restorable: false,
                state: ran.state,
                interrupted: false,
                origin: None,
                stopped: None,
                restarted_from: Vec::new(),
            })
            .collect()
    }

    pub(super) fn forget(&self, space: &SpaceId) {
        self.0.lock().unwrap().retain(|_, ran| ran.space != *space);
    }

    pub(super) fn ran(&self, execution: &ExecutionId) -> Option<Ran> {
        self.0.lock().unwrap().get(execution).cloned()
    }

    pub(super) fn state(&self, space: &SpaceId) -> Option<shoal_protocol::state::AgentState> {
        let ran = self.0.lock().unwrap();
        (ran.values()).find(|ran| ran.space == *space)?.state
    }
}
