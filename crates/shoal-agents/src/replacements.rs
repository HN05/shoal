//! How a running agent comes back under a new wrapper.
use anyhow::Result;

use crate::{Agents, agent::Agent, daemon::Daemon, model::Space};

/// What brings an agent back with its session once its wrapper is gone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Replacement {
    /// A restart, through the command that restores its session.
    Restart,
    /// A stop and a restore from the agent queue, whose launch resumes the
    /// session itself, as an ACP agent's does.
    Relaunch,
    Unavailable,
}

impl Agents {
    /// What replaces the wrapper of the agent `name` in `space`, which
    /// a restart can resume when `resumable`.
    pub(crate) async fn replacement(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        (name, resumable): (&Agent, bool),
    ) -> Result<Replacement> {
        if resumable {
            return Ok(Replacement::Restart);
        }
        let settings = daemon.settings().space_settings(space).await?;
        let launch = crate::agents::agent_integration(&settings, name).launch();
        Ok(match launch.resumes_sessions() {
            true => Replacement::Relaunch,
            false => Replacement::Unavailable,
        })
    }
}
