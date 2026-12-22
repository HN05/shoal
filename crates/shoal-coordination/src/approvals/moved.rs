use std::collections::{BTreeSet, HashMap};

use crate::{Coordination, daemon::Daemon};
use anyhow::Result;
use futures_util::future::join_all;
use shoal_ids::space_ids::SpaceId;

use super::{ApprovalRequest, DecisionStatus, routing::PassedFrom};

/// Nearest first, across the machines of the hub.
type Above = HashMap<SpaceId, Vec<SpaceId>>;

impl Coordination {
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

    async fn above_now(&self, daemon: &dyn Daemon, spaces: BTreeSet<SpaceId>) -> Result<Above> {
        let among: Vec<SpaceId> = spaces.iter().cloned().collect();
        let mut here = shoal_store::tree::ancestors_among(&self.store.state(), &among);
        let elsewhere =
            join_all((spaces.iter()).map(|space| daemon.hub().ancestors_elsewhere(space)));
        let above = (spaces.iter())
            .zip(elsewhere.await)
            .map(|(space, elsewhere)| {
                let here = here.remove(space).unwrap_or_default();
                let chain = here
                    .into_iter()
                    .map(|ancestor| ancestor.id)
                    .chain(elsewhere?);
                Ok((space.clone(), chain.collect()))
            });
        above.collect()
    }
}

fn awaited_decider(request: &ApprovalRequest) -> Option<&SpaceId> {
    let decider = request.decider.as_ref()?;
    (request.status == DecisionStatus::Pending && !decider.is_root()).then_some(decider)
}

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
