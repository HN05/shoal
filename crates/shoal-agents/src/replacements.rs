use anyhow::Result;

use crate::{Agents, agent::Agent, daemon::Daemon, model::Space};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Replacement {
    Restart,
    /// The launch resumes the session itself, as an ACP agent's does.
    Relaunch,
    Unavailable,
}

impl Agents {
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
