use shoal_selectors::Selector;
use std::collections::HashMap;
use std::time::Duration;

use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use crate::acquired_leases::{Acquired, Device, Held};
use crate::daemon::Daemon;
use crate::sleepers::Sleeper;
use crate::{
    Leases,
    callers::{Caller, Requester},
    model::Workspace,
    state::WorkspaceState,
    time::UnixTime,
};
use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::model::{KeptKind, KeptLease};

#[derive(Debug, Clone, Copy)]
pub(crate) enum Taken {
    Overslept(Duration),
    Memory,
    Given(SpaceNumber),
}

impl std::fmt::Display for Taken {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Overslept(limit) => {
                let minutes = limit.as_secs() / 60;
                write!(f, "stopped after {minutes} minutes asleep")
            }
            Self::Memory => f.write_str("stopped to free memory"),
            Self::Given(number) => write!(
                f,
                "given to space {number}",
                number = Selector::from(number)
            ),
        }
    }
}

impl Leases {
    pub async fn stop_leases_of_long_sleepers(&self, daemon: &dyn Daemon) -> Result<()> {
        let now = UnixTime::now();
        let overdue: HashMap<SpaceId, Sleeper> = (self.sleepers(daemon, None).await?.into_iter())
            .filter(|sleeper| sleeper.overdue(now))
            .map(|sleeper| (sleeper.space.clone(), sleeper))
            .collect();
        if overdue.is_empty() {
            return Ok(());
        }
        for lease in self.acquired_leases().await? {
            let sleeper = (lease.acquirer.agent_space()).and_then(|space| overdue.get(space));
            if let Some(sleeper) = sleeper.filter(|_| lease.held.running()) {
                let taken = Taken::Overslept(sleeper.keeps_running);
                self.stop_running(daemon, &lease, sleeper, taken).await;
            }
        }
        Ok(())
    }

    pub async fn stop_a_sleepers_running_lease(&self, daemon: &dyn Daemon) -> Result<bool> {
        let sleepers = self.sleepers(daemon, None).await?;
        let leases = self.acquired_leases().await?;
        for sleeper in &sleepers {
            let held = (leases.iter()).filter(|lease| {
                lease.held.running() && lease.acquirer.agent_space() == Some(&sleeper.space)
            });
            for lease in held {
                if self
                    .stop_running(daemon, lease, sleeper, Taken::Memory)
                    .await
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Returns whether any lease went, so the request claims again.
    pub(crate) async fn give_to_request(
        &self,
        daemon: &dyn Daemon,
        (id, number): (&SpaceId, SpaceNumber),
        caller: &Caller,
        freeing: Vec<Vec<Acquired>>,
        device: Device,
    ) -> bool {
        let requester = (!caller.outranks_asleep_agents()).then_some(id);
        let sleepers = match self.sleepers(daemon, requester).await {
            Ok(sleepers) => sleepers,
            Err(error) => {
                crate::log!("asleep agents unread for a busy request: {error:#}");
                return false;
            }
        };
        let Some(given) = lowest_ranked(&sleepers, freeing) else {
            return false;
        };
        // A set goes whole or not at all, as far as Shoal can tell before.
        let leases: Vec<&Acquired> = given.iter().map(|(lease, _)| lease).collect();
        if !self.all_releasable(daemon, &leases).await {
            return false;
        }
        let mut any = false;
        for (lease, since) in &given {
            let released = self.release_acquired_lease(daemon, lease, Some(*since), device);
            if let Some(holding) = released.await {
                tell_taken(daemon, lease, &holding, Taken::Given(number)).await;
                any = true;
            }
        }
        any
    }

    async fn all_releasable(&self, daemon: &dyn Daemon, leases: &[&Acquired]) -> bool {
        for lease in leases {
            let workspace = daemon.spaces().workspace_by_id(&lease.workspace).await;
            if !workspace.is_ok_and(|workspace| workspace.state == WorkspaceState::Ready) {
                return false;
            }
        }
        true
    }

    pub async fn kept_by(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<Vec<KeptLease>> {
        let sleepers = self.sleepers(daemon, None).await?;
        let Some(sleeper) = sleepers.iter().find(|sleeper| sleeper.space == *id) else {
            return Ok(Vec::new());
        };
        let leases = self.acquired_leases().await?.into_iter();
        Ok(
            (leases.filter(|lease| lease.acquirer.agent_space() == Some(id)))
                .map(|lease| kept(lease.held, sleeper))
                .collect(),
        )
    }

    async fn stop_running(
        &self,
        daemon: &dyn Daemon,
        lease: &Acquired,
        sleeper: &Sleeper,
        why: Taken,
    ) -> bool {
        let since = Some(sleeper.since);
        let released = self.release_acquired_lease(daemon, lease, since, Device::ShutDown);
        let Some(workspace) = released.await else {
            return false;
        };
        tell_taken(daemon, lease, &workspace, why).await;
        true
    }
}

fn kept(held: Held, sleeper: &Sleeper) -> KeptLease {
    let until = (held.running()).then(|| sleeper.since + sleeper.keeps_running);
    let (kind, name) = match held {
        Held::Simulator { name } => (KeptKind::Simulator, Some(name)),
        Held::Containers => (KeptKind::Containers, None),
        Held::Permit { pool, .. } => (KeptKind::Resource, Some(pool)),
    };
    KeptLease { kind, name, until }
}

/// The set whose highest-ranked holder ranks lowest, of those every lease of
/// which a sleeper holds, each lease with when its holder fell asleep.
fn lowest_ranked(
    sleepers: &[Sleeper],
    freeing: Vec<Vec<Acquired>>,
) -> Option<Vec<(Acquired, UnixTime)>> {
    let holder = |lease: &Acquired| {
        let space = lease.acquirer.agent_space()?;
        let mut ranked = sleepers.iter().enumerate();
        let (rank, sleeper) = ranked.find(|(_, sleeper)| sleeper.space == *space)?;
        Some((rank, sleeper.since))
    };
    (freeing.into_iter())
        .filter_map(|leases| {
            let holders = leases.iter().map(holder).collect::<Option<Vec<_>>>()?;
            let highest = holders.iter().map(|(rank, _)| *rank).max()?;
            let since = holders.into_iter().map(|(_, since)| since);
            Some((
                (highest, leases.len()),
                leases.into_iter().zip(since).collect(),
            ))
        })
        .min_by_key(|(order, _)| *order)
        .map(|(_, given)| given)
}

async fn tell_taken(
    daemon: &dyn Daemon,
    lease: &Acquired,
    workspace: &Workspace,
    why: impl std::fmt::Display,
) {
    let Some(space) = lease.acquirer.agent_space() else {
        return;
    };
    let message = taken_message(&lease.held, workspace, why);
    daemon.messages().tell_agent(space, message).await;
}

fn taken_message(held: &Held, workspace: &Workspace, why: impl std::fmt::Display) -> String {
    format!(
        "While you slept, Shoal took back your {held} in space {}: {why}. `{}` gets it back.",
        Selector::from(workspace.number),
        held.acquire_command(Selector::from(workspace.number))
    )
}

#[cfg(test)]
mod tests;
