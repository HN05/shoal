//! The snapshot the agent queue ranks, of the service's waiting entries.
use std::collections::HashMap;

use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_protocol::time::UnixTime;
use shoal_schedule::snapshot::Snapshot;

use super::Recorded;
use crate::{
    daemon::Ranking,
    queue::{
        cache_needs::{CacheNeeds, ConsumerWork, consumers},
        ranking::entries::{in_arrival_order, waiting},
    },
};

impl Ranking for Recorded {
    /// The queue's waiting entries and the pooled starts a test offers,
    /// with no space ranked of its own, nothing but commands waiting on
    /// anything and no PR conflicting, which the stand-in records none of. Each
    /// cache a waiting run needs is about to warm.
    fn ranking_snapshot(&self) -> BoxFuture<'_, Result<Snapshot>> {
        let agents = self.service();
        Box::pin(async move {
            let oneshots = agents.agent_queue.waiting_oneshots();
            let state = agents.store.state();
            let mut entries = waiting(&state, &HashMap::new(), &|_| Ok(false), &oneshots)?;
            for consumer in consumers(&state, &oneshots) {
                let demands = match &consumer.work {
                    ConsumerWork::Run(CacheNeeds::Command { demands, .. }) => &demands[..],
                    ConsumerWork::Run(CacheNeeds::Warming(_)) => &[],
                    ConsumerWork::Job(_) | ConsumerWork::Launch(_) => continue,
                };
                let entry = entries.iter_mut().find(|entry| entry.id == consumer.entry);
                if let Some(entry) = entry {
                    let now = UnixTime::now();
                    let awaited = demands
                        .iter()
                        .map(|demand| demand.awaited(consumer.since, now));
                    entry.awaits = awaited.flatten().chain(consumer.behind).collect();
                }
            }
            let offers = self.pool_offers.lock().unwrap().clone();
            for offer in &offers {
                entries.push(offer.ranked(&|_| Ok(false))?);
            }
            Ok(Snapshot {
                entries: in_arrival_order(entries),
                command_waits: agents.command_waits(),
                ..Snapshot::default()
            })
        })
    }
}
