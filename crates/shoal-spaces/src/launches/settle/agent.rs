//! The agent a start runs: what refuses it, and the one it settles on.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::Launch;

use super::{
    Round,
    decide::{self, Step},
    reads,
    settings::SoFar,
};
use crate::{agent::Agent, config::Effective};

impl Spaces {
    /// Refuses an agent that is off or that no command starts, a model it
    /// cannot take, and an agent that cannot start from the fork the launch
    /// names, under the settings of where it goes so far. Another machine
    /// checks its own.
    pub(super) async fn check_agent(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        so_far: SoFar<'_>,
        round: &Round<'_>,
    ) -> Result<()> {
        if round.elsewhere {
            return Ok(());
        }
        let settings = self.start_settings(daemon, launch, so_far, round).await?;
        let default = settings.agent.default.clone();
        let Some(agent) = launch.agent.clone().or(default) else {
            return Ok(());
        };
        crate::agents::ensure_known(&agent, &settings)?;
        let model = crate::agents::resolve_model(&settings, &agent, launch.model.clone());
        crate::agents::check_model(&settings, &agent, &model)?;
        if launch.fork.is_some() {
            crate::agents::ensure_forks(&settings, &agent)?;
        }
        Ok(())
    }

    /// The agent the start runs: the one it names, else the default under
    /// `settings`, else one the caller picks. Another machine settles its
    /// own, and one the hub may place the start on may have a default, so a
    /// start without any leaves its agent to the launch.
    pub(super) fn settled_agent(
        &self,
        launch: &Launch,
        settings: &Effective,
        round: &Round<'_>,
    ) -> Step<Option<Agent>> {
        if round.elsewhere {
            return Step::Settled(launch.agent.clone());
        }
        let default = settings.agent.default.clone();
        if let Some(agent) = launch.agent.clone().or(default) {
            return Step::Settled(Some(agent));
        }
        let installed = match round.asks.picks {
            true => reads::installed_agents(settings, launch),
            false => Vec::new(),
        };
        decide::agent_choice(installed)
    }
}
