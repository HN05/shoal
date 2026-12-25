use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use crate::model::{AgentResume, QueueEntry, ResumeOutcome, Space};
use crate::stopped_work::PermissionTargets;
use shoal_daemon_base::callers::Caller;
use shoal_protocol::protocol::RetryStart;
use shoal_protocol::space_names::SpaceSelector;

impl Agents {
    pub(super) async fn retry_launch(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        space: &Space,
        launch: QueueEntry,
        resume: &AgentResume,
    ) -> Result<ResumeOutcome> {
        let selector = SpaceSelector::id(&space.id);
        if let Some(change) = &resume.change {
            let targets = PermissionTargets {
                agents: &[],
                launches: std::slice::from_ref(&selector),
            };
            (self.change_stopped_permissions(daemon, targets, change, caller)).await?;
        }
        let start = match resume.now {
            true => RetryStart::Now,
            false => RetryStart::Queued,
        };
        let entry = self.retry_failed_launch(daemon, &launch.id, start).await?;
        (self.record_user_interaction(daemon, caller, &selector)).await;
        Ok(ResumeOutcome::Queued {
            entries: vec![entry],
            commands: Vec::new(),
        })
    }
}
