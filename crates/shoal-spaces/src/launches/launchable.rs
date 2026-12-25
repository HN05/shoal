use anyhow::{Result, bail};
use shoal_protocol::hub::Member;
use shoal_protocol::launches::Launch;

use crate::Spaces;
use crate::daemon::Daemon;

impl Spaces {
    /// A launch that leaves the agent to that machine's default, a machine that
    /// has not described itself and one that has not registered the repository
    /// go ahead, for that machine to decide.
    pub(super) async fn ensure_launches(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        machine: &Member,
        origin: Option<&str>,
    ) -> Result<()> {
        let Some(agent) = &launch.agent else {
            return Ok(());
        };
        let origin = origin.map(shoal_protocol::repository::OriginKey::of);
        let (origin, agent) = (origin.as_ref(), agent.name());
        if listed(machine, origin).is_none_or(|agents| agents.iter().any(|name| name == agent)) {
            return Ok(());
        }
        let machines = daemon.machines().joined_machines().await?;
        bail!(refusal(machine, &machines, origin, agent))
    }
}

fn listed<'a>(
    machine: &'a Member,
    origin: Option<&shoal_protocol::repository::OriginKey>,
) -> Option<&'a [String]> {
    (machine.capacity.as_ref()).and_then(|capacity| capacity.agents_in(origin))
}

fn refusal(
    machine: &Member,
    machines: &[Member],
    origin: Option<&shoal_protocol::repository::OriginKey>,
    agent: &str,
) -> String {
    let launching: Vec<&str> = (machines.iter())
        .filter(|other| other.connected && other.id != machine.id)
        .filter(|other| {
            listed(other, origin).is_some_and(|agents| agents.iter().any(|a| a == agent))
        })
        .map(|other| other.name.as_str())
        .collect();
    let place = match origin {
        Some(_) => "in this repository",
        None => "outside a repository",
    };
    let others = match launching.is_empty() {
        true => "no connected machine can".to_owned(),
        false => format!("machines that can: {}", launching.join(", ")),
    };
    format!(
        "machine {} cannot launch agent {agent} {place}; {others}",
        machine.name
    )
}

#[cfg(test)]
mod tests;
