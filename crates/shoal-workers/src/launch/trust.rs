use std::path::{Path, PathBuf};

use crate::{
    agents::{
        AgentHome,
        trust::{TrustFile, repositories_trusted},
    },
    caller::Caller,
    client::connection::CommandPaths,
    launch::environment,
    model::Repository,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::transcripts::AgentEnvironment;

enum Holder<'a> {
    /// The space whose worktree it is.
    Worktree(&'a SpaceId),
    Repository(&'a Repository),
}

/// Trusts a worktree once the daemon keeps where the space's `[env]`, changed
/// by `profile`, puts the tool's config, for repository removal.
pub(super) async fn space(
    file: &TrustFile,
    caller: Caller<'_>,
    home: AgentHome<'_>,
    profile: &crate::ai::Environment,
    added: &[PathBuf],
) {
    let paths = caller.paths;
    let mut configured = environment::agent_environment(paths, home.space).await;
    profile.layer(&mut configured, &paths.home);
    let environment = AgentEnvironment::new(&paths.home, &configured, caller.env);
    if home.space.worktree().is_none() {
        let launch = (home.path(), added);
        return directory(file, paths, &environment, home.repository, launch).await;
    }
    keep_config_location(file, paths, Holder::Worktree(home.id()), &environment).await;
    let trusted = file.launch_paths(home.repository, home.path(), added);
    warn(file.trust(&environment, &trusted));
}

/// The daemon keeps it for the removal or move of `holder`'s repository.
/// Failure only warns.
async fn keep_config_location(
    file: &TrustFile,
    paths: &CommandPaths,
    holder: Holder<'_>,
    environment: &AgentEnvironment<'_>,
) {
    let environment = environment.config_variables();
    // The tools' default locations are always cleaned.
    if environment.is_empty() {
        return;
    }
    let kept = match holder {
        Holder::Worktree(space) => {
            crate::client::workspaces::keep_agent_environment(paths, space, environment).await
        }
        Holder::Repository(repository) => {
            crate::client::repositories::keep_agent_environment(paths, &repository.id, environment)
                .await
        }
    };
    if let Err(error) = kept {
        eprintln!(
            "warning: removing or moving the repository may leave {} trust entries behind: {error:#}",
            file.tool()
        );
    }
}

/// A repository's removal or move cleans the entries for its paths, as that of
/// each repository whose workspaces directory is among them does. Other paths
/// stay trusted, such as the `root_dir` of a space without a repository.
pub(super) async fn directory(
    file: &TrustFile,
    paths: &CommandPaths,
    environment: &AgentEnvironment<'_>,
    repository: Option<&Repository>,
    (directory, added): (&Path, &[PathBuf]),
) {
    let trusted = file.launch_paths(repository, directory, added);
    keep_trusted_config_location(file, paths, repository, &trusted, environment).await;
    warn(file.trust(environment, &trusted));
}

async fn keep_trusted_config_location(
    file: &TrustFile,
    paths: &CommandPaths,
    repository: Option<&Repository>,
    trusted: &[PathBuf],
    environment: &AgentEnvironment<'_>,
) {
    if let Some(repository) = repository {
        keep_config_location(file, paths, Holder::Repository(repository), environment).await;
        return;
    }
    // The tools' default locations are always cleaned, so need no lookup.
    if environment.config_variables().is_empty() {
        return;
    }
    match crate::client::repositories::list(paths).await {
        Ok(registered) => {
            for repository in repositories_trusted(&registered, trusted) {
                let holder = Holder::Repository(repository);
                keep_config_location(file, paths, holder, environment).await;
            }
        }
        Err(error) => eprintln!(
            "warning: removing or moving a repository may leave {} trust entries behind: {error:#}",
            file.tool()
        ),
    }
}

fn warn(warnings: Vec<String>) {
    for warning in warnings {
        eprintln!("warning: {warning}");
    }
}
