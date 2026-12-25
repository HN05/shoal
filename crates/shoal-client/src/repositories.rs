use shoal_ids::repository_ids::RepositoryId;
use std::{collections::BTreeMap, path::PathBuf};

use anyhow::Result;

use crate::connection::{Daemon, call, pages, request};
use shoal_protocol::{
    config::edit::Change,
    hub::{directory::HubView, repository_listing::RepositoryListing},
    model::{
        Branch, BranchTarget, CheckoutSync, KeptBranch, LocalConfigEdit, MovedRepository,
        Repository, RepositoryMoves, RepositoryRemoval, RepositoryRemovalPreview, SyncedRepository,
        WorktreeRepository,
    },
    protocol::RepositoryMethod,
    repository::Selector,
};

#[cfg(not(target_arch = "wasm32"))]
mod contribution;

#[cfg(not(target_arch = "wasm32"))]
pub use contribution::{ContributionHold, register_contribution};

pub async fn list(daemon: &impl Daemon) -> Result<Vec<Repository>> {
    request(daemon, RepositoryMethod::ListRepositories).await
}

/// The repositories the other joined machines register, with the hub's
/// machines; none on a machine in no hub.
pub async fn elsewhere(daemon: &impl Daemon) -> Result<Option<HubView>> {
    request(daemon, RepositoryMethod::RepositoriesElsewhere).await
}

pub async fn listing(daemon: &impl Daemon) -> Result<RepositoryListing> {
    request(daemon, RepositoryMethod::RepositoryListing).await
}

pub async fn register(
    daemon: &impl Daemon,
    source: Selector,
    name: Option<String>,
    path: Option<PathBuf>,
    shared: bool,
) -> Result<Repository> {
    let method = RepositoryMethod::RegisterRepository {
        source,
        name,
        path,
        shared,
    };
    request(daemon, method).await
}

/// The registered repository the worktree at `path`, outside Shoal,
/// belongs to, or those the caller picks among.
pub async fn worktree_repository(
    daemon: &impl Daemon,
    path: PathBuf,
) -> Result<WorktreeRepository> {
    request(daemon, RepositoryMethod::WorktreeRepository { path }).await
}

pub async fn rename(
    daemon: &impl Daemon,
    repository: Selector,
    name: String,
) -> Result<Repository> {
    request(
        daemon,
        RepositoryMethod::RenameRepository { repository, name },
    )
    .await
}

pub async fn share(daemon: &impl Daemon, repository: Selector, shared: bool) -> Result<Repository> {
    request(
        daemon,
        RepositoryMethod::ShareRepository { repository, shared },
    )
    .await
}

/// Remove `repository` on the joined machine `machine` names, or on this
/// one; `force` deletes its checkout's worktrees outside Shoal with it.
pub async fn remove(
    daemon: &impl Daemon,
    repository: Selector,
    machine: Option<String>,
    force: bool,
) -> Result<RepositoryRemoval> {
    let method = RepositoryMethod::RemoveRepository {
        repository,
        machine,
        force,
    };
    request(daemon, method).await
}

pub async fn preview_removal(
    daemon: &impl Daemon,
    repository: Selector,
    machine: Option<String>,
    force: bool,
) -> Result<RepositoryRemovalPreview> {
    let method = RepositoryMethod::PreviewRepositoryRemoval {
        repository,
        machine,
        force,
    };
    request(daemon, method).await
}

/// What moving every repository into `root`, or into the configured root,
/// would move; `regular_dir` lets a root that is not a mount point pass.
pub async fn plan_moves(
    daemon: &impl Daemon,
    root: Option<PathBuf>,
    regular_dir: bool,
) -> Result<RepositoryMoves> {
    request(
        daemon,
        RepositoryMethod::PlanRepositoryMoves { root, regular_dir },
    )
    .await
}

pub async fn move_all(daemon: &impl Daemon, regular_dir: bool) -> Result<Vec<MovedRepository>> {
    request(daemon, RepositoryMethod::MoveRepositories { regular_dir }).await
}

pub async fn sync(daemon: &impl Daemon, repository: Selector) -> Result<SyncedRepository> {
    request(daemon, RepositoryMethod::SyncRepository { repository }).await
}

pub async fn failing_syncs(daemon: &impl Daemon) -> Result<Vec<CheckoutSync>> {
    pages(daemon, RepositoryMethod::FailingSyncs).await
}

pub async fn branches(daemon: &impl Daemon, repository: Selector) -> Result<Vec<Branch>> {
    request(daemon, RepositoryMethod::ListBranches { repository }).await
}

pub async fn kept_branches(
    daemon: &impl Daemon,
    repository: Option<String>,
) -> Result<Vec<KeptBranch>> {
    request(daemon, RepositoryMethod::KeptBranches { repository }).await
}

/// Delete the kept `branches`, each only while it is at the commit given.
pub async fn delete_kept_branches(
    daemon: &impl Daemon,
    branches: Vec<BranchTarget>,
) -> Result<Vec<KeptBranch>> {
    request(daemon, RepositoryMethod::DeleteKeptBranches { branches }).await
}

pub async fn local_config_path(daemon: &impl Daemon, repository: Selector) -> Result<PathBuf> {
    request(daemon, RepositoryMethod::LocalConfigPath { repository }).await
}

/// The repository's local config file, whose directory the daemon reserves
/// when the repository has none yet, with its text once the file exists.
#[cfg(not(target_arch = "wasm32"))]
pub async fn local_config(
    daemon: &impl Daemon,
    repository: Selector,
) -> Result<crate::output::repositories::LocalConfig> {
    use anyhow::Context as _;

    let path = local_config_path(daemon, repository).await?;
    let toml = match std::fs::read_to_string(&path) {
        Ok(text) => Some(text),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
        Err(error) => return Err(error).with_context(|| format!("read {}", path.display())),
    };
    Ok(crate::output::repositories::LocalConfig { path, toml })
}

pub async fn edit_local_config(
    daemon: &impl Daemon,
    repository: Selector,
    shared: bool,
    changes: Vec<Change>,
) -> Result<LocalConfigEdit> {
    request(
        daemon,
        RepositoryMethod::EditLocalConfig {
            repository,
            shared,
            changes,
        },
    )
    .await
}

/// Keep where a chat agent of `repository` keeps its configuration for the
/// repository's removal or move, as
/// [`crate::workspaces::keep_agent_environment`] does for a workspace's
/// agent.
pub async fn keep_agent_environment(
    daemon: &impl Daemon,
    repository: &RepositoryId,
    environment: BTreeMap<String, String>,
) -> Result<()> {
    call(
        daemon,
        RepositoryMethod::KeepRepositoryAgentEnvironment {
            repository: repository.clone(),
            environment,
        },
    )
    .await?;
    Ok(())
}

#[cfg(test)]
mod tests;
