//! The agents a trigger's launch meets and starts, the agent queue the
//! runner's jobs wait in, and the load they count for at admission.
use std::collections::HashSet;
use std::sync::Arc;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::launches::{Launch, LaunchSource};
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
            spaces.extend(self.agents.queued_agent_workspaces().await?);
            Ok(spaces)
        })
    }
}

impl Queue for Manager {
    fn queue_entries(&self) -> BoxFuture<'_, Result<Vec<QueueEntry>>> {
        Box::pin(self.agents.queue_entries(self))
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

    fn lock_admission(&self) -> BoxFuture<'_, Box<dyn Send + '_>> {
        Box::pin(async move {
            let guard: Box<dyn Send + '_> =
                Box::new(self.agents.agent_queue().lock_admission().await);
            guard
        })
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
                .launch(&self.daemon(), launch, source, None)
                .await?;
            Ok(launched.space.id)
        })
    }
}

impl Manager {
    /// The load of each job starting or running, as admission counts it.
    pub(crate) async fn job_activities(&self) -> Result<Vec<Activity>> {
        let loads = self.runner.job_loads(self).await?;
        Ok((loads.into_iter())
            .map(|load| Activity::Job {
                age: load.age,
                cost: load.cost,
                memory: load.memory,
            })
            .collect())
    }
}
