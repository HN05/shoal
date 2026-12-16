use std::collections::HashMap;

use anyhow::{Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{Member, directory::Listed};

use super::target::Target;
use crate::client::output::agents::Skipped;
use crate::{
    agent::Agent,
    cli::{
        args::SpaceTargets,
        commands::space_selection::{self, Chosen},
        context::Context,
        ui::Acting,
    },
    model::{RunningAgent, Space},
    sessions::Origin,
    time::UnixTime,
};

pub(super) struct Selection {
    pub spaces: Vec<Target>,
    pub skipped: Vec<Skipped>,
    /// The places of the agents of each selected space of this machine,
    /// for the executions whose wrappers run in a terminal host.
    pub places: HashMap<SpaceId, Vec<Origin>>,
    /// The user named the spaces, so the command reports a space where no
    /// agent of the filter runs.
    pub named: bool,
}

/// The daemon lists only the agents a scoped caller may restart, and the hub
/// only the spaces of other machines its scope reaches.
pub(super) async fn load(
    ctx: &Context,
    targets: SpaceTargets,
    agent: Option<&Agent>,
    acting: &Acting,
) -> Result<Selection> {
    let named = !targets.space.is_empty();
    let chosen = spaces(ctx, targets, acting).await?;
    let agents = crate::client::agents::all(&ctx.paths).await?;
    let mut selection = select(chosen.here, &agents, agent, named);
    select_elsewhere(&mut selection, chosen.elsewhere, agent, named);
    Ok(selection)
}

pub(super) async fn spaces(
    ctx: &Context,
    targets: SpaceTargets,
    acting: &Acting,
) -> Result<Chosen> {
    if targets.all {
        return Ok(Chosen {
            here: space_selection::reached_here(ctx).await?,
            elsewhere: Vec::new(),
        });
    }
    let located = space_selection::located(ctx, targets, false, acting).await?;
    Ok(Chosen::of(located))
}

/// Each named space goes to the daemon, which picks the agent it restarts
/// and says why it restarts none. Without names, a space goes only when
/// one of its executions that Shoal did not stop may run `agent`.
fn select(
    spaces: Vec<Space>,
    agents: &[RunningAgent],
    agent: Option<&Agent>,
    named: bool,
) -> Selection {
    let mut selection = Selection {
        spaces: Vec::new(),
        skipped: Vec::new(),
        places: HashMap::new(),
        named,
    };
    for space in spaces {
        let theirs: Vec<_> = (agents.iter())
            .filter(|running| running.space_id == space.id)
            .collect();
        let may_restart =
            |running: &&RunningAgent| running.stopped.is_none() && may_run(running, agent);
        if !named && !theirs.iter().any(may_restart) {
            continue;
        }
        let places = (theirs.iter())
            .filter_map(|running| running.origin.clone())
            .collect();
        selection.places.insert(space.id.clone(), places);
        selection.spaces.push(space.into());
    }
    selection
}

/// Whether `running` may run `agent`; an execution whose wrapper is gone
/// may run any agent.
fn may_run(running: &RunningAgent, agent: Option<&Agent>) -> bool {
    agent.is_none() || running.agent.is_none() || running.agent.as_ref() == agent
}

/// Each named space goes to its machine, whose daemon picks the agent, or
/// refuses the request when the machine is offline. Without names, a space
/// goes when its machine last reported a matching agent running there, and
/// one of an offline machine is skipped, naming the machine.
fn select_elsewhere(
    selection: &mut Selection,
    elsewhere: Vec<(Listed, Member)>,
    agent: Option<&Agent>,
    named: bool,
) {
    let now = UnixTime::now();
    for (listed, machine) in elsewhere {
        let running = (listed.space.running.as_ref())
            .filter(|running| agent.is_none_or(|agent| *running == agent));
        let target = Target::elsewhere(&listed, machine.clone());
        match running {
            _ if named => selection.spaces.push(target),
            None => {}
            Some(_) if machine.connected => selection.spaces.push(target),
            Some(running) => selection.skipped.push(Skipped {
                space: target.name.clone(),
                agent: Some(running.clone()),
                machine: target.machine_name(),
                reason: machine.offline(now),
            }),
        }
    }
}

/// Refused before any restart, as the daemon would refuse it. The daemon
/// refuses each space outside the caller's scope by its scope token, so a
/// process that cleared it stays refused.
pub(super) fn ensure_below(ctx: &Context, spaces: &[Target]) -> Result<()> {
    let own = crate::env::own_space(&ctx.env);
    ensure!(
        own.is_some()
            && ctx.paths.is_scoped()
            && spaces.iter().all(|space| Some(&space.id) != own.as_ref()),
        "scoped processes restart only the spaces below their own; finish their own with shoal done"
    );
    Ok(())
}

pub(super) fn into_targets(chosen: Chosen) -> Vec<Target> {
    let elsewhere =
        (chosen.elsewhere.into_iter()).map(|(listed, machine)| Target::elsewhere(&listed, machine));
    (chosen.here.into_iter().map(Target::from))
        .chain(elsewhere)
        .collect()
}

#[cfg(test)]
mod tests;
