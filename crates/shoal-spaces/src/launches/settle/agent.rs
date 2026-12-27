use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::Result;
use shoal_protocol::launches::{Launch, settling::OpenChoice};

use super::{Round, reads, settings::SoFar, step::Step};
use crate::{agent::Agent, config::Effective, config::modes::ModeName};

impl Spaces {
    pub(super) async fn check_agent(
        &self,
        daemon: &dyn Daemon,
        launch: &Launch,
        so_far: SoFar<'_>,
        round: &Round<'_>,
    ) -> Result<()> {
        if let Some(tiers) = &launch.agent_settings.tiers {
            tiers.validate()?;
        }
        let settings = self.start_settings(daemon, launch, so_far, round).await?;
        let Some(agent) = launch
            .agent
            .clone()
            .or_else(|| first_ranked(launch, &settings))
        else {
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

    pub(super) fn settled_agent(
        &self,
        launch: &Launch,
        settings: &Effective,
        round: &Round<'_>,
    ) -> Step<Option<Agent>> {
        if let Some(agent) = launch
            .agent
            .clone()
            .or_else(|| first_ranked(launch, settings))
        {
            return Step::Settled(Some(agent));
        }
        let installed = match round.asks.picks {
            true => reads::installed_agents(settings, launch),
            false => Vec::new(),
        };
        agent_choice(installed)
    }
}

/// The best profile of the agent tiers `launch` takes under `settings`,
/// which the queue may swap for another of them, such as one of another
/// family than the parent's agent.
pub(in crate::launches) fn first_ranked(launch: &Launch, settings: &Effective) -> Option<Agent> {
    let mode = launch.mode.clone().unwrap_or(ModeName::DEFAULT);
    let tiers = settings
        .agent_choice(&mode, &launch.agent_settings, None)
        .tiers;
    tiers.agents().next().cloned()
}

/// Without any installed agent, as for a caller that does not pick, it stays
/// unnamed for the launch, which the machine it goes to resolves or refuses,
/// naming `--agent`.
fn agent_choice(installed: Vec<Agent>) -> Step<Option<Agent>> {
    match installed.is_empty() {
        true => Step::Settled(None),
        false => Step::Open(OpenChoice::Agent { options: installed }),
    }
}

#[cfg(test)]
mod tests;
