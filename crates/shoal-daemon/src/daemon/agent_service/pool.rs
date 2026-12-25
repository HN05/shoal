//! The hub's pool as the agent queue reads it: the starts and CI jobs the
//! hub offers this machine, each in this machine's repository of its
//! origin, and the claims that hold room for those its admission bid for.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::{
    daemon::{Pool, PoolRecords},
    queue::pooled::{ClaimStep as PooledStep, ClaimedWork, PoolClaim, PooledOffer},
};
use shoal_core::launches::labels::mode_for_labels;
use shoal_daemon_base::jobs::JobCost;
use shoal_hub::{ClaimStep, ClaimedWork as HubWork};
use shoal_ids::repository_ids::RepositoryId;
use shoal_protocol::config::modes::ModeName;
use shoal_protocol::hub::pool::{PooledTask, PooledWork};
use shoal_protocol::progress::Blocker;

use super::AgentRecords;
use crate::daemon::{Manager, log};

impl Manager {
    /// The pooled starts and CI jobs the hub last offered this machine that
    /// it has not bid for, each in this machine's repository of its origin.
    pub(super) async fn pooled_offers(&self) -> Result<Vec<PooledOffer>> {
        let offers = self.hub.pool_offers().await?;
        if offers.is_empty() {
            return Ok(Vec::new());
        }
        let repositories = self.repositories.list();
        let mut pooled = Vec::new();
        for offer in offers {
            let task = offer.task;
            let repository = match task.request.origin.as_deref() {
                Some(origin) => {
                    shoal_core::repository::with_origin(
                        &repositories,
                        origin,
                        &shoal_git::origins(),
                    )
                    .await
                }
                None => None,
            };
            let job = task.job().cloned();
            let blockers = offered_blockers(&task);
            let mode = self
                .offered_mode(&task, repository.map(|found| &found.id))
                .await;
            let rank = task.handover().map(|(_, rank)| *rank);
            pooled.push(PooledOffer {
                blocker_revision: task.blocker_revision(),
                number: task.number,
                rank,
                space: task.space,
                name: task.name.to_string(),
                repository: repository.map(|repository| repository.id.clone()),
                priority: task.priority,
                queued_at: task.queued_at,
                scarcity: offer.scarcity,
                job,
                blockers,
                mode,
            });
        }
        Ok(pooled)
    }

    /// The mode the start `task` takes here once claimed, in `repository`:
    /// the one it names, else the one the item labels it carries call for
    /// under this machine's modes, as its start here chooses it. None for
    /// the default mode, and for a CI job.
    async fn offered_mode(
        &self,
        task: &PooledTask,
        repository: Option<&RepositoryId>,
    ) -> Option<ModeName> {
        let launch = match &task.work {
            PooledWork::Start { launch, .. } => launch,
            PooledWork::Handover { .. } => return handed_over_mode(task),
            PooledWork::CiJob { .. } => return None,
        };
        let labels = launch.item_labels.as_deref().unwrap_or_default();
        let reads_labels = launch.mode.is_none() && !labels.is_empty();
        let Some(repository) = repository.filter(|_| reads_labels) else {
            return launch.mode.clone();
        };
        let modes = match self.repositories.repository_settings(repository).await {
            Ok(settings) => shoal_core::config::modes::shapes(&settings.modes),
            Err(error) => {
                log!(
                    "pooled space {}: its modes do not resolve here: {error:#}",
                    task.space
                );
                return None;
            }
        };
        mode_for_labels(launch, &modes, labels).unwrap_or_else(|error| {
            log!(
                "pooled space {}: its mode does not resolve here: {error:#}",
                task.space
            );
            None
        })
    }
}

/// The mode the agent of the space handed over in `task` runs in, as the
/// machine it left resolved it into the start's request.
fn handed_over_mode(task: &PooledTask) -> Option<ModeName> {
    let agent = task.request.agent.as_ref()?;
    agent.mode.as_deref().map(ModeName::from)
}

/// What the start `task` waits for, as its caller's machine named each
/// blocker in a form every machine reads. One that reads as no blocker
/// would hold the start for good, so it is left out, as the daemon's log
/// says.
fn offered_blockers(task: &PooledTask) -> Vec<Blocker> {
    let PooledWork::Start { launch, .. } = &task.work else {
        return Vec::new();
    };
    (launch.blockers.iter())
        .filter_map(|named| match named.parse::<Blocker>() {
            Ok(blocker) => Some(blocker),
            Err(error) => {
                log!(
                    "pooled space {}: blocker {named} reads as none: {error:#}",
                    task.space
                );
                None
            }
        })
        .collect()
}

impl Pool for Manager {
    fn pooled_offers(&self) -> BoxFuture<'_, Result<Vec<PooledOffer>>> {
        Box::pin(self.pooled_offers())
    }

    fn hold_pooled<'a>(
        &'a self,
        offer: &'a PooledOffer,
        claimed: ClaimedWork,
        displaces: bool,
    ) -> BoxFuture<'a, Result<()>> {
        let held = (&offer.space, offer.repository.clone());
        Box::pin(
            self.hub
                .hold_pooled(held, offer.blocker_revision, hub_work(claimed), displaces),
        )
    }
}

impl PoolRecords for AgentRecords {
    fn admission_interests(&self) -> Vec<shoal_store::watches::Interest> {
        vec![shoal_hub::pool_claims_interest()]
    }

    fn pool_claims(&self, state: &shoal_store::State) -> Vec<PoolClaim> {
        (shoal_hub::pool_claims(state).into_iter())
            .filter_map(|claimed| {
                Some(PoolClaim {
                    step: held_step(claimed.step)?,
                    space: claimed.space,
                    repository: claimed.repository,
                    work: queue_work(claimed.work),
                    asked_at_once: claimed.asked_at_once,
                })
            })
            .collect()
    }
}

/// The step of a pooled claim at `step`, none for a CI job this machine
/// queued itself, which counts toward job room through its own entry.
fn held_step(step: ClaimStep) -> Option<PooledStep> {
    match step {
        ClaimStep::Bidding => Some(PooledStep::Bidding),
        ClaimStep::Claimed => Some(PooledStep::Claimed),
        ClaimStep::Recorded => Some(PooledStep::Recorded),
        ClaimStep::Queued => None,
    }
}

/// The hub's record of what a claim holds room for, of `claimed`.
fn hub_work(claimed: ClaimedWork) -> HubWork {
    match claimed {
        ClaimedWork::Start => HubWork::Start,
        ClaimedWork::LightStart => HubWork::LightStart,
        ClaimedWork::Job(cost) => HubWork::Job {
            memory: cost.memory(),
        },
    }
}

/// What the claim the hub records as `work` holds room for in the queue.
fn queue_work(work: HubWork) -> ClaimedWork {
    match work {
        HubWork::Start | HubWork::Handover => ClaimedWork::Start,
        HubWork::LightStart => ClaimedWork::LightStart,
        HubWork::Job { memory } => {
            ClaimedWork::Job(memory.map_or(JobCost::default(), JobCost::counted_at))
        }
    }
}

#[cfg(test)]
mod tests;
