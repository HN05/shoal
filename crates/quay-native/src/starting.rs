use std::{ffi::OsStr, ops::ControlFlow};

use anyhow::Result;
use quay_core::starts::{StartChoices, StartItem, StartOf};
use shoal_client::{config, connection::Connector, launches};
use shoal_protocol::{
    agent::Agent,
    forge::items::reference::ItemInput,
    launches::{
        ItemChoice, Launch, StartTarget,
        settling::{Answers, Dialogue, ModeOption, OpenChoice, Settling},
    },
    protocol::ConfigTarget,
};

/// What the daemon offers a new thread on `of`: the modes its dialogue
/// leaves open, the agent a start in the usual one runs where it names
/// none, and the agents `search_path` holds.
pub(crate) async fn choices(
    connector: &Connector,
    of: &StartOf,
    search_path: &OsStr,
) -> Result<StartChoices> {
    let picking = Dialogue {
        answers: Answers::Picks,
        ..Dialogue::default()
    };
    let modes = launches::settle(connector, launch_on(of), picking).await?;
    let modes = offered_modes(modes);
    let usual = Launch {
        mode: modes.first().map(|mode| mode.name.clone()),
        ..launch_on(of)
    };
    let default_agent = default_agent(connector, usual).await?;
    let target = ConfigTarget::Repository(of.repository.clone().into());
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

/// The start of a thread on `of` that names nothing else.
pub(crate) fn launch_on(of: &StartOf) -> Launch {
    let named = |number: u64| Some(ItemChoice::Named(ItemInput::Number(number)));
    let (issue, pr) = match of.item {
        Some(StartItem::Issue(number)) => (named(number), None),
        Some(StartItem::Pr(number)) => (None, named(number)),
        None => (None, None),
    };
    Launch {
        target: Some(StartTarget::Repository(of.repository.to_string())),
        issue,
        pr,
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
