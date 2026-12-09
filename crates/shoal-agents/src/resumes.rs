//! `shoal resume` of a space's agent, which the space's daemon decides and
//! carries out. `docs/design/agent-lifecycle.md` says what a resume brings
//! back.
mod launches;
mod saved;
mod turns;

pub use turns::CONTINUE_MESSAGE;

use anyhow::{Result, bail, ensure};

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{AgentResume, ResumeOutcome, Space};
use shoal_daemon_base::callers::Caller;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    /// Resume the agent of the space `selector` names as `resume` says, for
    /// `caller`, whose scope the request was checked against; without
    /// executions, a turn an interrupt ended continues and a failed launch
    /// queues again before anything saved restores.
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
                    "an interrupted turn continues in its running agent, which keeps its permissions; restart the agent with --permission instead"
                );
                return self.continue_turn(&space, agent).await;
            }
            if let Some(launch) = self.failed_launch_of(&space.id).await? {
                let outcome = self.retry_launch(daemon, caller, &space, launch, &resume);
                return outcome.await;
            }
        }
        self.restore_saved(daemon, caller, &space, resume).await
    }

    /// Refuse `space` when it is a workspace whose agent waits for its
    /// preparation, naming what moves that on; a chat has no setup.
    async fn refuse_held_preparation(&self, space: &Space) -> Result<()> {
        let Some(worktree) = space.worktree() else {
            return Ok(());
        };
        let runs = !self.space_executions(&space.id).await?.is_empty();
        if let Some(hold) = worktree.preparation_hold(runs) {
            bail!(hold.refusal(&space.name, space.number));
        }
        Ok(())
    }
}
