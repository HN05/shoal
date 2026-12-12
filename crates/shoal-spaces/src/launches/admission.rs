//! Refusing a start whose agent this machine's queue would never admit,
//! before anything is recorded. See `docs/design/queue.md#limits`.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Result, ensure};
use shoal_protocol::launches::Launch;

use super::shape::Shape;
use crate::{
    config::{
        Effective, MachineLimit,
        modes::{self, ModeName, Weight},
    },
    protocol::ConfigTarget,
    scope::Caller,
};

impl Spaces {
    pub(crate) fn ensure_local_mode(&self, settings: &Effective, mode: &ModeName) -> Result<()> {
        modes::ensure_startable(mode)?;
        let weight = modes::get(&settings.modes, mode)?.weight;
        ensure!(
            admits(self.config.current().machine.max_heavy_agents, weight),
            "this machine admits no heavy agent in mode {mode} because machine.max_heavy_agents is 0. \
             Move the space to a machine that admits heavy agents first"
        );
        Ok(())
    }

    /// Refuses `launch`, of `shape`, where [`ensure_admits`] does
    /// under this machine's limit and its mode's weight.
    pub(super) async fn ensure_machine_admits(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        shape: &Shape,
        caller: &Caller,
    ) -> Result<()> {
        let limit = self.config.current().machine.max_heavy_agents;
        // Only a machine that admits no heavy agent refuses one, so the
        // modes are read only there.
        if limit != MachineLimit::Fixed(0) {
            return Ok(());
        }
        // A space without a repository resolves its mode in the global
        // config, as the queue weighs it, wherever it was started from.
        let modes = match shape.repository {
            true => self.launch_modes(daemon, launch, caller).await?,
            false => self.target_modes(daemon, ConfigTarget::Global).await?,
        };
        let weight = (modes.get(shape.mode.as_str())).map_or(Weight::Heavy, |mode| mode.weight);
        ensure_admits(launch, limit, weight)
    }
}

/// Refuse the start of an agent of `weight` that would wait in the queue of
/// a machine whose `max_heavy_agents` is `limit`, where it never starts: a
/// heavy agent where the limit is 0. One that skips the queue never waits
/// here, nor one this machine claimed from the hub's pool, as it claims only
/// with room.
fn ensure_admits(launch: &Launch, limit: MachineLimit, weight: Weight) -> Result<()> {
    let queued_here = !launch.now && launch.pooled.is_none();
    ensure!(
        !queued_here || admits(limit, weight),
        "this machine admits no heavy agent, since its `machine.max_heavy_agents` is 0; \
         start it on a machine that does with `--machine`, or raise the limit here"
    );
    Ok(())
}

fn admits(limit: MachineLimit, weight: Weight) -> bool {
    weight == Weight::Light || limit != MachineLimit::Fixed(0)
}

#[cfg(test)]
mod tests;
