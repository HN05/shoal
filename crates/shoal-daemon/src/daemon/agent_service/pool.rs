//! The hub's pool as the agent queue reads it: the starts the hub offers
//! this machine, each in this machine's repository of its origin, and the
//! claims that hold a slot for those its admission bid for.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_agents::{
    daemon::{Pool, PoolRecords},
    queue::pooled::{ClaimStep as PooledStep, ClaimedWork, PoolClaim, PooledOffer},
};
use shoal_hub::ClaimStep;

use super::AgentRecords;
use crate::daemon::Manager;

impl Manager {
    /// The pooled starts the hub last offered this machine that it has not
    /// bid for, each in this machine's repository of its origin.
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
            pooled.push(PooledOffer {
                space: task.space,
                name: task.name.to_string(),
                repository: repository.map(|repository| repository.id.clone()),
                priority: task.priority,
                queued_at: task.queued_at,
                scarcity: offer.scarcity,
                job,
            });
        }
        Ok(pooled)
    }
}

impl Pool for Manager {
    fn pooled_offers(&self) -> BoxFuture<'_, Result<Vec<PooledOffer>>> {
        Box::pin(self.pooled_offers())
    }

    fn hold_pooled<'a>(
        &'a self,
        offer: &'a PooledOffer,
        _claimed: ClaimedWork,
        displaces: bool,
    ) -> BoxFuture<'a, Result<()>> {
        let repository = offer.repository.clone();
        Box::pin(self.hub.hold_pooled(&offer.space, repository, displaces))
    }
}

impl PoolRecords for AgentRecords {
    fn pool_claims(&self, state: &shoal_store::State) -> Vec<PoolClaim> {
        (shoal_hub::pool_claims(state).into_iter())
            .filter_map(|claimed| {
                Some(PoolClaim {
                    step: start_step(claimed.step)?,
                    space: claimed.space,
                    repository: claimed.repository,
                    work: ClaimedWork::Start,
                })
            })
            .collect()
    }
}

/// The step of a pooled start's claim at `step`, none for a CI job's: a
/// queued job counts toward job room through its own entry.
fn start_step(step: ClaimStep) -> Option<PooledStep> {
    match step {
        ClaimStep::Bidding => Some(PooledStep::Bidding),
        ClaimStep::Claimed => Some(PooledStep::Claimed),
        ClaimStep::Recorded => Some(PooledStep::Recorded),
        ClaimStep::Queued => None,
    }
}
