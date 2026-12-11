//! The snapshot the agent queue ranks, of the service's waiting entries.
use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_schedule::snapshot::Snapshot;

use super::Recorded;
use crate::daemon::Ranking;

impl Ranking for Recorded {
    /// The queue's waiting entries and the pooled starts a test offers,
    /// with no space ranked of its own, nothing waiting on anything and no
    /// PR conflicting, which the stand-in records none of.
    fn ranking_snapshot(&self) -> BoxFuture<'_, Result<Snapshot>> {
        let agents = self.service();
        Box::pin(async move {
            let oneshots = agents.agent_queue.waiting_oneshots();
            let entries = (agents.store)
                .read(move |tx| {
                    crate::queue::ranking::entries::waiting(
                        tx.state(),
                        &HashMap::new(),
                        &|_| Ok(false),
                        &oneshots,
                    )
                })
                .await?;
            let offers = self.pool_offers.lock().unwrap().clone();
            let arrived = entries.len();
            let pooled = (offers.iter().enumerate())
                .map(|(index, offer)| offer.ranked(arrived + index, &|_| Ok(false)));
            let pooled: Vec<_> = pooled.collect::<Result<_>>()?;
            let entries = entries.into_iter().chain(pooled).collect();
            Ok(Snapshot {
                entries,
                ..Snapshot::default()
            })
        })
    }
}
