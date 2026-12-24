//! The agents a trigger's launch meets and starts, the agent queue the
//! runner's jobs wait in, and the load they count for at admission.
use crate::daemon::scope::Caller;
use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::queue::job_counts::JobActivity;
use shoal_daemon_base::claims::Claim;
use shoal_daemon_base::jobs::AdmittedJob;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{firing_ids::FiringId, queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::protocol::LaunchAnswer;
use shoal_protocol::runs::Tokens;
use shoal_runner::daemon::{Agents, Launches, Queue};

use crate::{
    daemon::{Manager, capacity::Activity},
    model::QueueEntry,
    state::QueueState,
};

impl Agents for Manager {
    fn agent_spaces(&self) -> BoxFuture<'_, Result<HashSet<SpaceId>>> {
        Box::pin(async move {
            let mut spaces = self.agents.recorded_agent_spaces().await?;
            spaces.extend(self.agents.queued_agent_workspaces());
            Ok(spaces)
        })
    }
}

impl Queue for Manager {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(self.agents.queue_entries(self))
    }

    fn job_entries(&self) -> Result<Vec<QueueEntry>> {
        self.agents.job_entries()
    }

    fn live_queue_entries(&self) -> BoxFuture<'_, Result<HashSet<QueueEntryId>>> {
        Box::pin(async move {
            let entries = self.agents.queue_entries(self).await?;
            Ok((entries.into_iter())
                .filter(|entry| entry.state != QueueState::Failed)
                .map(|entry| entry.id)
                .collect())
        })
    }

    fn started_launch<'a>(
        &'a self,
        entry: &'a QueueEntryId,
    ) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(self.agents.started_launch(entry))
    }

    fn queued_issues(&self) -> BoxFuture<'_, Result<HashSet<ItemRef>>> {
        Box::pin(self.agents.queued_issues())
    }

    fn job_could_start(&self) -> BoxFuture<'_, Result<bool>> {
        Box::pin(self.agents.job_could_start(self))
    }

    fn wake_admission(&self) {
        self.agents.agent_queue().wake();
    }

    fn queue_suspended(&self) -> bool {
        self.agents.agent_queue().holds_admission()
    }

    fn claim_admission(&self) -> BoxFuture<'_, Result<Claim>> {
        Box::pin(self.agents.claim_admission())
    }

    fn job_tokens(&self, space: &SpaceId) -> Option<Tokens> {
        self.agents.agent_queue().job_reported_tokens(space)
    }

    fn take_admitted_job(&self, entry: &QueueEntryId) -> Option<AdmittedJob> {
        self.agents.agent_queue().take_admitted_job(entry)
    }
}

impl Launches for Manager {
    fn launch(
        self: Arc<Self>,
        launch: Launch,
        source: LaunchSource,
    ) -> BoxFuture<'static, Result<SpaceId>> {
        Box::pin(async move {
            let launched = self
                .spaces
                .launch(&self.daemon(), launch, source, Caller::root())
                .await?;
            Ok(match launched {
                LaunchAnswer::Launched(launched) => launched.space.id,
                LaunchAnswer::Pooled(pooled) => pooled.space.id,
            })
        })
    }

    fn firing_launch<'a>(&'a self, firing: &'a FiringId) -> BoxFuture<'a, Result<Option<SpaceId>>> {
        Box::pin(super::firings::launch_of(self, firing))
    }
}

impl Manager {
    /// The load of each job starting or running, as admission counts it.
    pub(crate) async fn job_activities(&self) -> Result<Vec<JobActivity>> {
        let loads = self.runner.job_loads(self).await?;
        Ok((loads.into_iter())
            .map(|load| JobActivity {
                space: load.space,
                band: load.band,
                activity: Activity::Job {
                    age: load.age,
                    cost: load.cost,
                    memory: load.memory,
                    outlasting: load.outlasting,
                },
            })
            .collect())
    }
}
