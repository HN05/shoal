use shoal_protocol::reach::Question;
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

use anyhow::{Context as _, Result};
use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_refs::CommitId;

use crate::{
    agent::Agent,
    agents::{AgentHome, HomeRecords},
    client::connection::{CommandPaths, Daemon},
    config::Effective,
    model::{Repository, RepositoryPart, Space},
};
use shoal_core::named_commands::{Commands, expand_with_fields, uses_diff_base};
use shoal_protocol::space_names::SpaceSelector;

/// Unlike [`records`], works for a caller whose own space is on another
/// machine, which lists no repositories here.
pub async fn space(paths: &CommandPaths, selector: &SpaceSelector) -> Result<Space> {
    let spaces = crate::client::spaces::list(paths, Question::Control).await?;
    (spaces.find(selector)).with_context(|| format!("no space {selector}"))
}

pub async fn records(paths: &CommandPaths, selector: &SpaceSelector) -> Result<HomeRecords> {
    let space = space(paths, selector).await?;
    let repository = match space.repository_id() {
        Some(id) => {
            let listed = crate::client::repositories::list(paths).await;
            listed_repository(id, space.worktree().is_some(), listed)?
        }
        None => None,
    };
    Ok(HomeRecords { space, repository })
}

/// An agent in a worktree runs without its repository, with a warning: the
/// daemon lists a caller only its own space's. Without a worktree, the agent
/// works in the repository's checkout and needs it.
fn listed_repository(
    id: &RepositoryId,
    in_worktree: bool,
    listed: Result<Vec<Repository>>,
) -> Result<Option<Repository>> {
    let found = listed.and_then(|listed| {
        (listed.into_iter())
            .find(|repository| repository.id == *id)
            .with_context(|| format!("no repository {id}"))
    });
    match found {
        Ok(repository) => Ok(Some(repository)),
        Err(error) if in_worktree => {
            eprintln!("warning: could not look up the space's repository: {error:#}");
            Ok(None)
        }
        Err(error) => Err(error),
    }
}

pub async fn args(
    paths: &CommandPaths,
    home: AgentHome<'_>,
    settings: &Effective,
    name: &Agent,
) -> Result<Vec<OsString>> {
    let workspaces_dirs = workspaces_dirs(paths, home).await;
    home.args(settings, name, paths, &workspaces_dirs)
}

pub async fn dirs(
    paths: &CommandPaths,
    home: AgentHome<'_>,
    settings: &Effective,
    name: &Agent,
) -> Vec<PathBuf> {
    let workspaces_dirs = workspaces_dirs(paths, home).await;
    home.dirs(settings, name, paths, &workspaces_dirs)
}

pub async fn expand<P: RepositoryPart>(
    daemon: &impl Daemon,
    space: &Space<P>,
    commands: &Commands,
    name: &str,
    args: Vec<OsString>,
    fields: &[(&str, &OsStr)],
) -> Result<Vec<OsString>> {
    let diff_base = match space.worktree() {
        Some(_) => diff_base(daemon, &space.id, commands.get(name)).await?,
        None => None,
    };
    expand_with_fields(commands, name, space, args, fields, diff_base.as_ref())
}

/// None, with a warning, when the directories cannot be looked up.
async fn workspaces_dirs(paths: &CommandPaths, home: AgentHome<'_>) -> Vec<PathBuf> {
    let directories = crate::client::repositories::list(paths)
        .await
        .and_then(|registered| home.workspaces_dirs(&registered));
    directories.unwrap_or_else(|error| {
        eprintln!("warning: could not give the agent the workspaces directories: {error:#}");
        Vec::new()
    })
}

async fn diff_base(
    daemon: &impl Daemon,
    space: &SpaceId,
    argv: Option<&Vec<String>>,
) -> Result<Option<CommitId>> {
    if !argv.is_some_and(|argv| uses_diff_base(argv)) {
        return Ok(None);
    }
    let base = crate::client::diffs::diff_base(SpaceSelector::id(space));
    let base = base.send(daemon).await?;
    Ok(Some(base.commit))
}

#[cfg(test)]
mod tests;
