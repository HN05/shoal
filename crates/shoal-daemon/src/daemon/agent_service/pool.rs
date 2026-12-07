//! The hub's pool as the agent queue reads it: the starts the hub offers
//! this machine, each in this machine's repository of its origin, and the
//! claims that hold a slot for those its admission bid for.
use anyhow::Result;
use futures_util::future::BoxFuture;
use rusqlite::Connection;
use shoal_agents::{
    daemon::{Pool, PoolRecords},
    queue::pooled::{PoolClaim, PooledOffer},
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
        let repositories = self.repositories.list().await?;
        let mut pooled = Vec::new();
        for offer in offers {
            let task = offer.task;
            let repository = match task.request.origin.as_deref() {
                Some(origin) => shoal_core::repository::with_origin(&repositories, origin).await,
                None => None,
            };
            pooled.push(PooledOffer {
                space: task.space,
                name: task.name.to_string(),
                repository: repository.map(|repository| repository.id.clone()),
                priority: task.priority,
                queued_at: task.queued_at,
                scarcity: offer.scarcity,
            });
        }
        Ok(pooled)
    }
}

impl Pool for Manager {
    fn pooled_offers(&self) -> BoxFuture<'_, Result<Vec<PooledOffer>>> {
        Box::pin(self.pooled_offers())
    }

    fn hold_pooled<'a>(&'a self, offer: &'a PooledOffer) -> BoxFuture<'a, Result<()>> {
        Box::pin(self.hub.hold_pooled(&offer.space, offer.repository.clone()))
    }
}

impl PoolRecords for AgentRecords {
    fn pool_claims(&self, db: &Connection) -> Result<Vec<PoolClaim>> {
        // A queued CI job counts toward job room through its own entry. Its
        // claim counts here only while the machine queues it.
        Ok((shoal_hub::pool_claims(db)?.into_iter())
            .filter(|claimed| claimed.step != ClaimStep::Queued)
            .map(|claimed| PoolClaim {
                space: claimed.space,
                repository: claimed.repository,
                recorded: claimed.step == ClaimStep::Recorded,
            })
            .collect())
    }
}
