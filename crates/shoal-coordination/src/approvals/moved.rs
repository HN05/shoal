//! The pending requests of spaces that moved to another place in the tree,
//! which go up the tree they are in now. See `docs/design/spaces.md`.
use std::collections::{BTreeSet, HashMap};

use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use futures_util::future::join_all;
use shoal_ids::space_ids::SpaceId;
use shoal_store::among::Among;

use super::{ApprovalRequest, DecisionStatus, routing::PassedFrom};

/// The spaces above each space, nearest first, across the machines of the
/// hub.
type Above = HashMap<SpaceId, Vec<SpaceId>>;

impl Coordination {
    /// Pass the pending requests of this machine's spaces at or below the
    /// space `moved`, which may run on another machine, on to the parties
    /// above them now, where their decider is no longer above them, as once
    /// `moved` took another parent.
    pub async fn pass_on_moved(&self, daemon: &dyn Daemon, moved: &SpaceId) -> Result<()> {
        let requests = (self.store).read(|db| super::store::list(db, None)).await?;
        let requesters: BTreeSet<SpaceId> = (requests.iter())
            .filter(|request| awaited_decider(request).is_some())
            .map(|request| request.space_id.clone())
            .collect();
        let above = self.above_now(daemon, requesters).await?;
        for request in left_behind(requests, moved, &above) {
            if let Some(decider) = awaited_decider(&request) {
                (self.pass_on(daemon, &request, PassedFrom::Leaving(decider))).await;
            }
        }
        Ok(())
    }

    /// The spaces above each of `spaces` now: those here, then those the
    /// hub lists on other machines.
    async fn above_now(&self, daemon: &dyn Daemon, spaces: BTreeSet<SpaceId>) -> Result<Above> {
        let among = Among::new(&spaces);
        let mut here = (self.store)
            .read(move |db| shoal_store::tree::ancestors_among(db, &among))
            .await?;
        let elsewhere =
            join_all((spaces.iter()).map(|space| daemon.hub().ancestors_elsewhere(space)));
        let above = (spaces.iter())
            .zip(elsewhere.await)
            .map(|(space, elsewhere)| {
                let here = here.remove(space).unwrap_or_default();
                let chain = here
                    .into_iter()
                    .map(|ancestor| ancestor.id)
                    .chain(elsewhere);
                (space.clone(), chain.collect())
            });
        Ok(above.collect())
    }
}

/// The space that decides `request` while it waits: none once it is
/// decided, or while it waits on the user, whom space 0 stands for above
/// every space.
fn awaited_decider(request: &ApprovalRequest) -> Option<&SpaceId> {
    let decider = request.decider.as_ref()?;
    (request.status == DecisionStatus::Pending && !decider.is_root()).then_some(decider)
}

/// The pending `requests` of the space `moved` and the spaces below it
/// whose decider is no longer among the spaces `above` the space that made
/// each.
fn left_behind(
    requests: Vec<ApprovalRequest>,
    moved: &SpaceId,
    above: &Above,
) -> Vec<ApprovalRequest> {
    (requests.into_iter())
        .filter(|request| {
            let Some(decider) = awaited_decider(request) else {
                return false;
            };
            let chain = above.get(&request.space_id).map_or(&[][..], Vec::as_slice);
            let below_moved = &request.space_id == moved || chain.contains(moved);
            below_moved && !chain.contains(decider)
        })
        .collect()
}

#[cfg(test)]
mod tests;
