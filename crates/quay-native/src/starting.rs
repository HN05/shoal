use std::ffi::OsStr;

use anyhow::Result;
use quay_core::starts::StartChoices;
use shoal_client::{config, connection::Connector, launches};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::{
    agent::Agent,
    launches::{
        Launch, StartTarget,
        settling::{Answers, Dialogue, ModeOption, OpenChoice, Settling},
    },
    protocol::ConfigTarget,
};

/// What the daemon offers a new thread of `repository`: the modes its
/// dialogue leaves open, the agent a start in the usual one runs where it
/// names none, and the agents `search_path` holds.
pub(crate) async fn choices(
    connector: &Connector,
    repository: &RepositoryId,
    search_path: &OsStr,
) -> Result<StartChoices> {
    let picking = Dialogue {
        answers: Answers::Picks,
        ..Dialogue::default()
    };
    let modes = launches::settle(connector, launch_in(repository), picking).await?;
    let modes = offered_modes(modes);
    let usual = Launch {
        mode: modes.first().map(|mode| mode.name.clone()),
        ..launch_in(repository)
    };
    let settled = launches::settle(connector, usual, Dialogue::default()).await?;
    let target = ConfigTarget::Repository(repository.clone().into());
    let installed = config::installed_agents(connector, target, search_path).await?;
    Ok(StartChoices {
        modes,
        installed,
        default_agent: default_agent(settled),
    })
}

pub(crate) fn launch_in(repository: &RepositoryId) -> Launch {
    Launch {
        target: Some(StartTarget::Repository(repository.to_string())),
        ..Launch::default()
    }
}

/// The modes a round that picks leaves open. A start that only one mode
/// fits is settled without them.
fn offered_modes(round: Settling) -> Vec<ModeOption> {
    match round {
        Settling::Open(OpenChoice::Mode { options }) => options,
        _ => Vec::new(),
    }
}

/// The agent a round that picks nothing settled on.
fn default_agent(round: Settling) -> Option<Agent> {
    match round {
        Settling::Settled(settled) => settled.agent,
        _ => None,
    }
}

#[cfg(test)]
mod tests;
