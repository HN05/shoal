//! The agent a start runs: what refuses it, and the one it settles on.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::{Launch, settling::OpenChoice};

use super::{Round, reads, settings::SoFar, step::Step};
use crate::{agent::Agent, config::Effective};

impl Spaces {
    /// Refuses an agent that is off or that no command starts, a model it
    /// cannot take, and an agent that cannot start from the fork the launch
    /// names, under the settings of where it goes so far.
    pub(super) async fn check_agent(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        so_far: SoFar<'_>,
        round: &Round<'_>,
    ) -> Result<()> {
        let settings = self.start_settings(daemon, launch, so_far, round).await?;
        ensure_agent_fits(launch, &settings)
    }

    /// The agent the start runs: the one it names, else the default under
    /// `settings`, else one the caller picks. A start without any leaves
    /// its agent to the launch.
    pub(super) fn settled_agent(
        &self,
        launch: &Launch,
        settings: &Effective,
        round: &Round<'_>,
    ) -> Step<Option<Agent>> {
        let default = settings.agent.default.clone();
        if let Some(agent) = launch.agent.clone().or(default) {
            return Step::Settled(Some(agent));
        }
        let installed = match round.asks.picks {
            true => reads::installed_agents(settings, launch),
            false => Vec::new(),
        };
        agent_choice(installed)
    }
}

/// Refuses the agent `launch` names, else the default under `settings`,
/// where it is off or no command starts it, it cannot take the model, or it
/// cannot start from the fork the launch names.
pub(super) fn ensure_agent_fits(launch: &Launch, settings: &Effective) -> Result<()> {
    let default = settings.agent.default.clone();
    let Some(agent) = launch.agent.clone().or(default) else {
        return Ok(());
    };
    crate::agents::ensure_known(&agent, settings)?;
    let model = crate::agents::resolve_model(settings, &agent, launch.model.clone());
    crate::agents::check_model(settings, &agent, &model)?;
    if launch.fork.is_some() {
        crate::agents::ensure_forks(settings, &agent)?;
    }
    Ok(())
}

/// The agent picked among the `installed` ones, for a start that names
/// none and that no default here names one for. Without any, as for a
/// caller that does not pick, it stays unnamed for the launch, which the
/// machine it goes to resolves or refuses, naming `--agent`.
fn agent_choice(installed: Vec<Agent>) -> Step<Option<Agent>> {
    match installed.is_empty() {
        true => Step::Settled(None),
        false => Step::Open(OpenChoice::Agent { options: installed }),
    }
}

#[cfg(test)]
mod tests;
