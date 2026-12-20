use shoal_protocol::reach::Question;
use std::{
    ffi::{OsStr, OsString},
    path::PathBuf,
};

use anyhow::{Context as _, Result};
use shoal_refs::CommitId;

use crate::{
    agent::Agent,
    agents::{AgentHome, HomeRecords},
    client::connection::{CommandPaths, Daemon},
    config::Effective,
    model::Workspace,
};
use shoal_core::named_commands::{Commands, uses_diff_base};
use shoal_protocol::space_names::SpaceSelector;

pub async fn records(paths: &CommandPaths, selector: &SpaceSelector) -> Result<HomeRecords> {
    let spaces = crate::client::spaces::list(paths, Question::Control).await?;
    match spaces
        .find(selector)
        .with_context(|| format!("no space {selector}"))?
        .into_workspace()
    {
        Ok(workspace) => Ok(HomeRecords::Workspace(workspace)),
        Err(chat) => {
            let repository = match chat.repository_id() {
                Some(id) => Some(
                    (crate::client::repositories::list(paths).await?.into_iter())
                        .find(|repository| repository.id == *id)
                        .with_context(|| format!("no repository {id}"))?,
                ),
                None => None,
            };
            Ok(HomeRecords::Chat { chat, repository })
        }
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

pub async fn expand(
    daemon: &impl Daemon,
    home: AgentHome<'_>,
    commands: &Commands,
    name: &str,
    args: Vec<OsString>,
    fields: &[(&str, &OsStr)],
) -> Result<Vec<OsString>> {
    let diff_base = match home {
        AgentHome::Workspace(workspace) => diff_base(daemon, workspace, commands.get(name)).await?,
        AgentHome::Chat { .. } => None,
    };
    home.expand(commands, name, args, fields, diff_base.as_ref())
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
    workspace: &Workspace,
    argv: Option<&Vec<String>>,
) -> Result<Option<CommitId>> {
    if !argv.is_some_and(|argv| uses_diff_base(argv)) {
        return Ok(None);
    }
    let base = crate::client::diffs::diff_base(SpaceSelector::id(&workspace.id));
    let base = base.send(daemon).await?;
    Ok(Some(base.commit))
}
