use std::{ffi::OsStr, ops::ControlFlow};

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
    let default_agent = default_agent(connector, usual).await?;
    let target = ConfigTarget::Repository(repository.clone().into());
    let installed = config::installed_agents(connector, target, search_path).await?;
    Ok(StartChoices {
        modes,
        installed,
        default_agent,
    })
}

/// The agent a start of `launch` that names none runs, on the machine the
/// hub places it on.
async fn default_agent(connector: &Connector, launch: Launch) -> Result<Option<Agent>> {
    let mut dialogue = Dialogue::default();
    loop {
        let round = launches::settle(connector, launch.clone(), dialogue.clone()).await?;
        if let ControlFlow::Break(agent) = answered(round, &mut dialogue) {
            return Ok(agent);
        }
    }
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

/// The agent a `round` that answers nothing settled on, or none where it
/// leaves a choice open. A round the hub's placement ends goes on in
/// `dialogue`, which then names the machine placement chose, or skips the
/// one that dropped out.
fn answered(round: Settling, dialogue: &mut Dialogue) -> ControlFlow<Option<Agent>> {
    match round {
        Settling::Settled(settled) => ControlFlow::Break(settled.agent),
        Settling::Open(_) => ControlFlow::Break(None),
        Settling::Placed { decision } => {
            dialogue.placed = Some(decision);
            ControlFlow::Continue(())
        }
        Settling::DroppedOut { machine } => {
            dialogue.skipped.push(machine);
            dialogue.placed = None;
            ControlFlow::Continue(())
        }
    }
}

#[cfg(test)]
mod tests;
