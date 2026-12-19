use anyhow::{Context, Result};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::Located;
use shoal_protocol::protocol::{ApprovalMethod, Operation};
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::Read;

use super::{ApprovalRequest, DecisionStatus, row::Selected};
use crate::{Coordination, daemon::Daemon, scope::Caller};

/// Whether a coordinator approves `request` only while it holds a grant for
/// it: no permission governs it, and its target is one a space can hold.
fn decided_by_grant(request: &ApprovalRequest) -> bool {
    request.target.needs_grant() && request.governing().is_empty()
}

fn covers(grant: &ApprovalRequest, request: &ApprovalRequest) -> bool {
    grant.status == DecisionStatus::Approved
        && grant.target == request.target
        && grant.specification == request.specification
        && grant.lifetime == request.lifetime
}

/// Whether the coordinating agent of `space` may approve `request` as far
/// as grants go: one no grant decides, or one that a grant of `space`
/// covers, here or among `elsewhere`, the requests `space` made on the
/// machine that runs it.
pub(super) fn may_decide(
    read: &Read<'_>,
    space: &SpaceId,
    request: &ApprovalRequest,
    elsewhere: &[ApprovalRequest],
) -> Result<bool> {
    if !decided_by_grant(request) {
        return Ok(true);
    }
    let here = Selected::of_space(read.state(), space)
        .filter(|candidate| *candidate.target() == request.target)
        .requests(read)?;
    Ok((here.iter().chain(elsewhere)).any(|grant| covers(grant, request)))
}

impl Coordination {
    /// The requests the space `coordinator` made, as the machine that runs
    /// it lists them, where another machine runs it and approving `request`
    /// needs a grant; none otherwise.
    pub(super) async fn grants_elsewhere(
        &self,
        daemon: &dyn Daemon,
        coordinator: &SpaceId,
        request: &ApprovalRequest,
    ) -> Result<Vec<ApprovalRequest>> {
        if !decided_by_grant(request) || !daemon.hub().runs_elsewhere(coordinator).await {
            return Ok(Vec::new());
        }
        let selector = SpaceSelector::id(coordinator);
        let located = daemon.spaces().space_anywhere(&selector).await?;
        let Located::Elsewhere { machine, .. } = located else {
            return Ok(Vec::new());
        };
        let list = Operation::Approval(ApprovalMethod::ListApprovals {
            space: Some(selector),
        });
        let listed = (daemon.relay().ask_machine(&machine, list, Caller::root()))
            .await
            .with_context(|| {
                format!(
                    "the grants of space {coordinator}, on machine {}, cannot be read",
                    machine.name
                )
            })?;
        let requests = Vec::<ApprovalRequest>::try_from(listed)?;
        let made = requests
            .into_iter()
            .filter(|made| made.space_id == *coordinator);
        Ok(made.collect())
    }
}

#[cfg(test)]
mod tests;
