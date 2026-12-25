mod launches;
mod saved;
mod turns;

pub use turns::CONTINUE_MESSAGE;

use anyhow::{Result, ensure};

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{AgentResume, ResumeOutcome, Space};
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    pub async fn resume_space(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &SpaceSelector,
        resume: AgentResume,
    ) -> Result<ResumeOutcome> {
        let space = daemon.spaces().space(selector).await?;
        self.refuse_held_preparation(&space).await?;
        if resume.executions.is_empty() {
            if let Some(agent) = self.interrupted_agent(daemon, &space).await? {
                ensure!(
                    resume.change.is_none(),
                    "resuming an interrupted turn keeps the agent's current permissions. Use shoal restart with --permission to change them"
                );
                return self.continue_turn(daemon, &space, agent).await;
            }
            if let Some(launch) = self.failed_launch_of(&space.id).await? {
                let outcome = self.retry_launch(daemon, caller, &space, launch, &resume);
                return outcome.await;
            }
        }
        self.restore_saved(daemon, caller, &space, resume).await
    }

    async fn refuse_held_preparation(&self, space: &Space) -> Result<()> {
        let Some(_) = space.worktree() else {
            return Ok(());
        };
        let runs = !self.space_executions(&space.id).await?.is_empty();
        shoal_protocol::target_checks::resume(space, runs).require()
    }
}
