//! The pending requests of spaces that moved to another place in the tree,
//! which go up the tree they are in now. See `docs/design/spaces.md`.
use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use shoal_ids::space_ids::SpaceId;

use super::{ApprovalRequest, DecisionStatus, routing::PassedFrom};

impl Coordination {
    /// Pass the pending requests that the space `moved` and the spaces
    /// below it made on to the parties above them now, where their decider
    /// is no longer above them, as once `moved` took another parent.
    pub async fn pass_on_moved(&self, daemon: &dyn Daemon, moved: &SpaceId) -> Result<()> {
        let id = moved.clone();
        let (subtree, mut above, requests) = (self.store)
            .read(move |db| {
                let ancestors = shoal_store::tree::ancestors(db, &id)?;
                let above: Vec<SpaceId> = ancestors.into_iter().map(|space| space.id).collect();
                Ok((
                    shoal_store::tree::subtree(db, &id)?,
                    above,
                    super::store::list(db, None)?,
                ))
            })
            .await?;
        above.extend(daemon.hub().ancestors_elsewhere(moved).await);
        for request in left_behind(requests, &subtree, &above) {
            if let Some(decider) = &request.decider {
                (self.pass_on(daemon, &request, PassedFrom::Leaving(decider))).await;
            }
        }
        Ok(())
    }
}

/// The pending `requests` that spaces of `moved` made whose decider is
/// neither among them nor among `above`, the spaces above them now. Space
/// 0 is above every space, so what waits on the user stays.
fn left_behind(
    requests: Vec<ApprovalRequest>,
    moved: &[SpaceId],
    above: &[SpaceId],
) -> Vec<ApprovalRequest> {
    (requests.into_iter())
        .filter(|request| request.status == DecisionStatus::Pending)
        .filter(|request| moved.contains(&request.space_id))
        .filter(|request| {
            (request.decider.as_ref())
                .is_some_and(|decider| !moved.contains(decider) && !above.contains(decider))
        })
        .collect()
}

#[cfg(test)]
mod tests;
