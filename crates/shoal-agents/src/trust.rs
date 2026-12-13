//! The agents' trust entries for a repository's directories, which its
//! removal removes and its move carries to the new directories, in the
//! tools' default configs and wherever the repository's agents kept theirs,
//! and the locations the daemon keeps for them.
use std::{
    collections::BTreeMap,
    path::{Path, PathBuf},
};

use anyhow::{Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::space_names::SpaceSelector;

use shoal_daemon_base::alerts::AlertKind;

use crate::follow_ups::FollowUps;
use crate::{Agents, daemon::Daemon, log, model::Repository};
use shoal_store::kinds::{Index, Kind};
use shoal_store::{Key, Write};

shoal_store::stored_record! {
    /// The environment an agent of a repository ran in, whose locations the
    /// daemon keeps trust entries in. It outlives the repository until its
    /// removal has edited them.
    pub(crate) EnvironmentKind(StoredEnvironment) kind repository_agent_environments {
        const INDEXES: &'static [Index<StoredEnvironment>] = &[BY_REPOSITORY];

        fn key(kept: &StoredEnvironment) -> Key {
            let environment = serde_json::to_string(&kept.environment).expect("strings serialize");
            Key::of(&[kept.repository_id.as_str(), &environment])
        }
    }
    schema = crate::SCHEMA;
    writer = EnvironmentWriter;
    samples = vec![StoredEnvironment {
        repository_id: "repo".into(),
        environment: [("CLAUDE_CONFIG_DIR".to_owned(), "/home/user/.claude-work".to_owned())]
            .into(),
    }];
}

/// The environments kept for each repository.
const BY_REPOSITORY: Index<StoredEnvironment> = Index {
    name: "by_repository",
    key: |kept| Some(Key::new(kept.repository_id.as_str())),
};

/// Forget the environments kept for the repository `id`.
fn forget_environments(tx: &Write<'_>, id: &RepositoryId) {
    let state = tx.state();
    for kept in state.find::<EnvironmentKind>(&BY_REPOSITORY, &Key::new(id.as_str())) {
        tx.remove(&EnvironmentWriter::new(), &EnvironmentKind::key(kept));
    }
}

/// An environment kept for a repository.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredEnvironment {
    repository_id: RepositoryId,
    environment: BTreeMap<String, String>,
}

/// What happened to a repository's directories.
#[derive(Clone)]
pub enum TrustChange {
    /// The repository is removed, with the workspaces at these paths.
    Removed(Vec<PathBuf>),
    /// Its directories moved: each path it had, with the one it has now.
    Moved(Vec<(PathBuf, PathBuf)>),
}

impl TrustChange {
    /// Make the change to the trust entries for `repository` in the configs
    /// under `home` and those of `environments`; each failure comes back as
    /// a warning.
    fn apply(
        &self,
        home: &Path,
        repository: &Repository,
        environments: &[BTreeMap<String, String>],
    ) -> Vec<String> {
        match self {
            Self::Removed(workspace_paths) => crate::agents::forget_repository_trust(
                home,
                repository,
                workspace_paths,
                environments,
            ),
            Self::Moved(moves) => crate::agents::move_repository_trust(home, moves, environments),
        }
    }

    /// What the user reads when the change left entries unchanged.
    fn left_behind(&self, repository: &Repository) -> String {
        let name = repository.display_name();
        match self {
            Self::Removed(_) => format!("Removing repository {name} left agent trust entries"),
            Self::Moved(_) => format!("Moving repository {name} left agent trust entries"),
        }
    }
}

impl Agents {
    /// Make `change` to the agents' trust entries for `repository`'s
    /// directories, in the tools' default configs and in those its agents
    /// ran with; whether it read those, which a removal then forgets.
    /// Failures go to the log and in an alert to the user, never to the
    /// caller; a development build leaves the user's own files to the
    /// installed Shoal.
    pub async fn update_agent_trust(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        change: TrustChange,
    ) -> bool {
        if !shoal_core::build::changes_files_under(&self.paths.home) {
            return false;
        }
        let environments = self.agent_environments(&repository.id).await;
        let mut warnings = Vec::new();
        if let Err(error) = &environments {
            warnings.push(format!(
                "where its agents kept their configs is unknown: {error:#}"
            ));
        }
        let kept = environments.as_ref().map(Vec::clone).unwrap_or_default();
        let kept = self.editable_locations(kept);
        warnings.extend(self.edit_trust(repository, &change, kept).await);
        (self.report_trust_left(daemon, repository, &change, warnings)).await;
        environments.is_ok()
    }

    /// The kept agent config locations this build may edit: all of them
    /// where it changes user files, else only those in its home, which is
    /// not the user's, since an agent there may have inherited the user's
    /// own config location.
    fn editable_locations(
        &self,
        mut kept: Vec<BTreeMap<String, String>>,
    ) -> Vec<BTreeMap<String, String>> {
        if shoal_core::build::changes_user_files() {
            return kept;
        }
        let home = &self.paths.home;
        let canonical_home = std::fs::canonicalize(home).unwrap_or_else(|_| home.clone());
        // A location the agent never created has no canonical path.
        let in_home = |value: &String| {
            let path = Path::new(value);
            path.starts_with(home)
                || std::fs::canonicalize(path).is_ok_and(|path| path.starts_with(&canonical_home))
        };
        kept.retain(|environment| environment.values().all(in_home));
        kept
    }

    /// [`TrustChange::apply`] off the runtime, since it waits for other
    /// Shoal processes' locks on the config files.
    async fn edit_trust(
        &self,
        repository: &Repository,
        change: &TrustChange,
        environments: Vec<BTreeMap<String, String>>,
    ) -> Vec<String> {
        let home = self.paths.home.clone();
        let (repository, change) = (repository.clone(), change.clone());
        tokio::task::spawn_blocking(move || change.apply(&home, &repository, &environments))
            .await
            .unwrap_or_else(|error| vec![format!("the trust update ended: {error}")])
    }

    /// Log each of `warnings` and alert the user to them.
    async fn report_trust_left(
        &self,
        daemon: &dyn Daemon,
        repository: &Repository,
        change: &TrustChange,
        warnings: Vec<String>,
    ) {
        if warnings.is_empty() {
            return;
        }
        let name = repository.display_name();
        for warning in &warnings {
            log!("repository {name}: {warning}");
        }
        let message = format!(
            "{}: {}",
            change.left_behind(repository),
            warnings.join("; ")
        );
        self.follow_up(
            daemon,
            FollowUps::notify(None, AlertKind::TrustLeft, message),
        )
        .await;
    }

    /// [`Self::forget_agent_environments`] for the unregistered
    /// `repository`, logging a failure, which only keeps records no agent adds
    /// to again.
    pub async fn forget_agent_environments_logged(&self, repository: &Repository) {
        if let Err(error) = self.forget_agent_environments(&repository.id).await {
            let name = repository.display_name();
            log!("repository {name}: its agents' config locations stay recorded: {error:#}");
        }
    }

    /// Keep `environment`, the [`shoal_core::env::AGENT_CONFIG_VARIABLES`] an
    /// agent of the workspace runs with, for the repository's removal or
    /// move to update the agent's trust entries where they point. Other
    /// variables are ignored.
    pub async fn keep_agent_environment(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        environment: BTreeMap<String, String>,
    ) -> Result<()> {
        let workspace = daemon.spaces().workspace(selector).await?;
        self.keep_environment(workspace.repository_id(), environment)
            .await
    }

    /// [`Self::keep_agent_environment`] for a chat agent of the repository.
    pub async fn keep_repository_agent_environment(
        &self,
        daemon: &dyn Daemon,
        repository_id: &RepositoryId,
        environment: BTreeMap<String, String>,
    ) -> Result<()> {
        let repository = daemon.repositories().repository(repository_id).await?;
        self.keep_environment(&repository.id, environment).await
    }

    async fn keep_environment(
        &self,
        repository_id: &RepositoryId,
        mut environment: BTreeMap<String, String>,
    ) -> Result<()> {
        environment
            .retain(|name, _| shoal_core::env::AGENT_CONFIG_VARIABLES.contains(&name.as_str()));
        if environment.is_empty() {
            return Ok(());
        }
        self.store_agent_environment(repository_id, &environment)
            .await
    }

    /// Record `environment` for the repository once.
    async fn store_agent_environment(
        &self,
        repository_id: &RepositoryId,
        environment: &BTreeMap<String, String>,
    ) -> Result<()> {
        let kept = StoredEnvironment {
            repository_id: repository_id.to_owned(),
            environment: environment.clone(),
        };
        self.store
            .write(move |tx| {
                tx.put(&EnvironmentWriter::new(), kept);
                Ok(())
            })
            .await
    }

    /// What [`Self::keep_agent_environment`] kept for the repository with
    /// `id`, which may be removed already.
    pub async fn agent_environments(
        &self,
        id: &RepositoryId,
    ) -> Result<Vec<BTreeMap<String, String>>> {
        let state = self.store.state();
        let kept = state.find::<EnvironmentKind>(&BY_REPOSITORY, &Key::new(id.as_str()));
        Ok(kept.map(|kept| kept.environment.clone()).collect())
    }

    /// Forget what [`Self::keep_agent_environment`] kept for the removed
    /// repository with `id`, which no agent can add to again.
    async fn forget_agent_environments(&self, id: &RepositoryId) -> Result<()> {
        let id = id.to_owned();
        self.store
            .write(move |tx| {
                ensure!(
                    shoal_store::repository(&tx.state(), &id).is_none(),
                    "the repository is still registered"
                );
                forget_environments(tx, &id);
                Ok(())
            })
            .await
    }
}

#[cfg(test)]
mod tests;
