//! The agent queue's ranking, which a test sets.
use anyhow::Result;
use futures_util::future::BoxFuture;
use shoal_daemon_base::Absent;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::priority::Priority;

use super::Recorded;
use crate::daemon::Queue;

impl Queue for Recorded {
    fn has_queued_launch<'a>(&'a self, id: &'a SpaceId) -> BoxFuture<'a, Result<bool>> {
        Absent.has_queued_launch(id)
    }

    /// `ids` in the ranking's order, then those it leaves out, in the
    /// order given, at normal priority.
    fn ranked_spaces<'a>(
        &'a self,
        ids: &'a [SpaceId],
    ) -> BoxFuture<'a, Result<Vec<(SpaceId, Priority)>>> {
        let ranking = self.ranking.lock().unwrap().clone();
        let mut ranked: Vec<_> = (ranking.into_iter())
            .filter(|(id, _)| ids.contains(id))
            .collect();
        let unranked = (ids.iter()).filter(|id| !ranked.iter().any(|(ranked, _)| ranked == *id));
        let unranked: Vec<_> = unranked.map(|id| (id.clone(), Priority::NORMAL)).collect();
        ranked.extend(unranked);
        Box::pin(async move { Ok(ranked) })
    }
}
