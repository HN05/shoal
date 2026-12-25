pub mod entries;

use anyhow::Result;

use crate::Agents;
use crate::daemon::Daemon;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::priority::Priority;
use shoal_schedule::{
    ranking::Ranking,
    scheduler::{Ranked, Scheduler},
    snapshot::Snapshot,
    stopping::{Running, StopOrder},
};

impl Agents {
    pub async fn ranked_queue(&self, daemon: &dyn Daemon) -> Result<Vec<Ranked>> {
        let snapshot = daemon.ranking().ranking_snapshot().await?;
        Ok(Ranking.rank(&snapshot))
    }

    pub async fn ranked_spaces(
        &self,
        daemon: &dyn Daemon,
        ids: &[SpaceId],
    ) -> Result<Vec<(SpaceId, Priority)>> {
        let snapshot = daemon.ranking().ranking_snapshot().await?;
        Ok(Ranking.spaces_in_order(&snapshot, ids))
    }

    /// Without the queue's rank, its agents' spaces rank alike.
    pub async fn order_stops(&self, daemon: &dyn Daemon, running: Running) -> StopOrder {
        let mut snapshot = daemon
            .ranking()
            .ranking_snapshot()
            .await
            .unwrap_or_else(|error| {
                crate::log!("queue rank unavailable to the stop order: {error:#}");
                Snapshot::default()
            });
        snapshot.running = running;
        Ranking.stop_order(&snapshot)
    }
}
