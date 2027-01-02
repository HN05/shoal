//! What a restart checks before it stops the agent: that it can start again as
//! asked, and that the end of its turn will show.
use anyhow::{Context as _, Result, ensure};

use super::record::Recorded;
use crate::Agents;
use crate::agent::Agent;
use crate::config::Effective;
use crate::daemon::Daemon;
use crate::model::Space;
use shoal_protocol::executions::TrackedAgent;

impl Agents {
    pub(super) async fn ensure_starts(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        (agent, recorded): (&Agent, &Recorded),
    ) -> Result<()> {
        let restart = &recorded.restart;
        if restart.brief().is_none() {
            return Ok(());
        }
        let settings = daemon.settings().space_settings(space).await?;
        if !restart.fresh {
            return ensure_takes_prompt(&settings, agent);
        }
        // An agent between its wrappers is checked before the restart that
        // waits for it begins.
        let connected = (self.executions).with_agent(&recorded.execution, |agent| agent.tracked());
        let Some(tracked) = connected.await else {
            return Ok(());
        };
        let launcher = crate::terminal::launcher_program(&settings, self.config.inherited());
        ensure_launchable(&settings, launcher, &tracked)
            .with_context(|| format!("{agent} cannot start a new session"))
    }

    /// Why a restart that waits for the turn would never learn that it ended.
    pub(super) async fn unknown_turn_end(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        recorded: &Recorded,
    ) -> Result<Option<String>> {
        if recorded.restart.now || self.reported_turn(&recorded.execution).await.is_some() {
            return Ok(None);
        }
        let agent = (self.executions)
            .with_agent(&recorded.execution, |agent| agent.tracked().name)
            .await;
        let Some(agent) = agent else {
            return Ok(None);
        };
        let settings = daemon.settings().space_settings(space).await?;
        Ok((!settings.integration(&agent).reports_turn_ends()).then(|| {
            format!(
                "{agent} does not report when its turns end; restart it with --now, which interrupts the turn under way"
            )
        }))
    }
}

fn ensure_launchable(
    settings: &Effective,
    launcher: Option<&'static str>,
    agent: &TrackedAgent,
) -> Result<()> {
    crate::config::modes::get(&settings.modes, &agent.mode)?;
    crate::agents::ensure_available(&agent.name, settings, launcher)?;
    crate::agents::check_model(settings, &agent.name, &agent.model)
}

/// Shoal's own resume arguments take a prompt; a configured command only where
/// it says so.
fn ensure_takes_prompt(settings: &Effective, agent: &Agent) -> Result<()> {
    let configured = settings.resume_commands.get(agent.name());
    let takes = configured.is_none_or(|argv| argv.iter().any(|arg| arg.contains("{prompt}")));
    ensure!(
        takes,
        "the [agents.profiles.{agent}] resume_command takes no {{prompt}}; add it there, or restart with --fresh"
    );
    Ok(())
}

#[cfg(test)]
mod tests;
