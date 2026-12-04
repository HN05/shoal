//! The reviewer a review run asks for: the configured `review` command, an
//! agent that can review, or what its caller picks first.
use std::{collections::BTreeSet, ffi::OsStr};

use anyhow::{Context, Result, ensure};
use shoal_core::{agents, tools::program_available};
use shoal_protocol::reviews::{ReviewerAsk, ReviewerRequest, ReviewerSettings, SettledReviewer};

use crate::{Reviews, agent::Agent, config::Effective, daemon::Daemon, git, model::Workspace};

/// The configured command a manual review runs.
const MANUAL: &str = "review";

impl Reviews {
    /// The reviewer `request` asks for under the settings of `settings`. A
    /// manual review of a PR is refused unless its workspace is at the PR's
    /// head.
    pub async fn settle_reviewer(
        &self,
        daemon: &dyn Daemon,
        settings: &ReviewerSettings,
        request: &ReviewerRequest,
    ) -> Result<SettledReviewer> {
        let (workspace, settings) = match settings {
            ReviewerSettings::Workspace(selector) => {
                let workspace = daemon.spaces().workspace(selector).await?;
                let settings = daemon.settings().settings(&workspace).await?;
                (Some(workspace), settings)
            }
            ReviewerSettings::Repository(id) => {
                (None, daemon.settings().repository_settings(id).await?)
            }
        };
        let installed = installed_programs(&settings, OsStr::new(&request.search_path));
        let settled = settled_reviewer(&settings, request, &installed)?;
        if let (SettledReviewer::Manual, true, Some(workspace)) =
            (&settled, request.pull, workspace)
        {
            ensure_at_pull_head(&workspace).await?;
        }
        Ok(settled)
    }
}

/// The reviewer of `request` under `settings`, where `installed` holds the
/// agent programs the caller's search path has. Only an agent posts, so
/// choosing whether to post chooses one, as does a repository without a
/// manual command.
fn settled_reviewer(
    settings: &Effective,
    request: &ReviewerRequest,
    installed: &BTreeSet<String>,
) -> Result<SettledReviewer> {
    let available = |agent: &Agent| reviewer_available(settings, agent, installed);
    let manual = settings.commands.contains_key(MANUAL);
    let named = match &request.reviewer {
        ReviewerAsk::Manual => return Ok(SettledReviewer::Manual),
        ReviewerAsk::Agent { agent } => agent.clone(),
        ReviewerAsk::Ask if request.post.is_some() || !manual => None,
        ReviewerAsk::Ask => {
            let configured = configured_reviewer(settings);
            return Ok(SettledReviewer::Choice { configured });
        }
    };
    let Some(agent) = named.or_else(|| configured_reviewer(settings)) else {
        let names = agents::names(settings).into_iter();
        let options = names.filter(|agent| available(agent).is_ok()).collect();
        return Ok(SettledReviewer::PickAgent { options });
    };
    let model = agents::resolve_model(settings, &agent, request.model.clone());
    agents::check_model(settings, &agent, &model)?;
    available(&agent)?;
    let post = request.post.unwrap_or(settings.review.post);
    Ok(SettledReviewer::Agent { agent, post })
}

fn configured_reviewer(settings: &Effective) -> Option<Agent> {
    (settings.review.agent.clone()).or_else(|| settings.agent.default.clone())
}

/// The programs that start the agents of `settings` which `search_path`
/// holds.
fn installed_programs(settings: &Effective, search_path: &OsStr) -> BTreeSet<String> {
    (settings.launchers.values())
        .filter_map(|argv| argv.first())
        .filter(|program| program_available(program, search_path))
        .cloned()
        .collect()
}

/// Refuse a reviewer without a review template or whose review command's
/// program is not `installed`. A review runs without a session, so it needs
/// no terminal host.
fn reviewer_available(
    settings: &Effective,
    agent: &Agent,
    installed: &BTreeSet<String>,
) -> Result<()> {
    settings.check_reviewer(agent)?;
    let program = (settings.launchers.get(agent.name()))
        .and_then(|argv| argv.first())
        .with_context(|| {
            format!("unknown agent {agent:?}; set [agents.{agent}] command in Shoal config")
        })?;
    ensure!(
        installed.contains(program),
        "cannot start {agent}: {program} is not installed or not on PATH"
    );
    Ok(())
}

/// The review command reads the checkout, so a HEAD that moved past the PR
/// head would review commits the PR does not have.
async fn ensure_at_pull_head(workspace: &Workspace) -> Result<()> {
    let Some(at) = workspace.at() else {
        return Ok(());
    };
    let head = git::revision(&workspace.path, "HEAD", git::run).await?;
    ensure!(
        head.trim() == at.commit,
        "workspace {} has commits of its own on top of the PR's head, which a manual review would include; review with an agent, or remove the workspace to open the PR again",
        workspace.name
    );
    Ok(())
}

#[cfg(test)]
mod tests;
