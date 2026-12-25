//! The message wakes the agent, so the wrapper that runs it types its wake
//! prompt in the agent's terminal and the agent's hook delivers the message.
use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{ResumeOutcome, RunningAgent, Space};
use crate::state::AgentState;
use shoal_daemon_base::alerts::AlertKind;
use shoal_protocol::space_names::SpaceSelector;

pub const CONTINUE_MESSAGE: &str = "Continue where you left off.";

impl Agents {
    pub(super) async fn interrupted_agent(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
    ) -> Result<Option<RunningAgent>> {
        let selector = SpaceSelector::id(&space.id);
        let agents = self.space_agents(daemon, &selector).await?;
        Ok((agents.into_iter())
            .find(|agent| agent.interrupted && agent.state == Some(AgentState::Idle)))
    }

    pub(super) async fn continue_turn(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space: &Space,
        agent: RunningAgent,
    ) -> Result<ResumeOutcome> {
        let message = CONTINUE_MESSAGE.to_owned();
        (self.queue_agent_message(daemon, &space.id, AlertKind::AgentResumed, message)).await?;
        Ok(ResumeOutcome::Continued { agent: agent.agent })
    }
}
