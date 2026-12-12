//! What a reparent tells: the moved space's agent, the coordinators it
//! leaves and gains, and the machines whose requests below it pass on.
use crate::Spaces;
use crate::daemon::Daemon;
use crate::follow_ups::{FollowUp, FollowUps};
use crate::model::{Reparented, SpaceRef};
use crate::notifications::AlertKind;
use futures_util::future::join_all;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
    protocol::{ApprovalMethod, Operation},
};
use shoal_store::tree::Receiver;

/// What follows the reparent the caller of the space `by` made: nothing
/// when the space stayed where it was.
pub(super) fn follow_ups(reparented: &Reparented, by: SpaceId) -> FollowUps {
    if !reparented.changed {
        return FollowUps::default();
    }
    let id = reparented.space.id.clone();
    let kind = AlertKind::SpaceReparented;
    FollowUps::call(FollowUp::PassOnMoved(id.clone()))
        .then(FollowUp::TellAgent(id, kind, told_space(reparented)))
        .then(FollowUp::TellCoordinatorsOfMove(
            Box::new(reparented.clone()),
            by,
        ))
}

impl Spaces {
    /// Passes on the pending requests of the spaces at or below the moved
    /// space `id`, on every machine of the hub, whose decider is no longer
    /// above them. Where a space below `id` runs on another machine, the
    /// spaces above it are read from the hub, so the machines pass on once
    /// the hub lists where `id` went.
    pub(crate) async fn pass_on_moved(&self, daemon: &dyn Daemon, id: &SpaceId) {
        let machines = match may_reach_elsewhere(&daemon.hub().below_elsewhere(id).await) {
            true => daemon.machines().other_machines().await,
            false => Vec::new(),
        };
        if !machines.is_empty() && !daemon.hub().listed(id).await {
            crate::log!("the hub has not listed where {id} moved; its old place may keep requests");
        }
        let coordination = daemon.coordination();
        let passed = coordination.pass_on_moved(daemon.coordination_daemon(), id);
        if let Err(error) = passed.await {
            crate::log!("requests below {id} not passed on: {error:#}");
        }
        join_all((machines.iter()).map(|machine| tell_moved(daemon, machine, id))).await;
    }

    /// Tells the coordinators the moved space left and gained, each once,
    /// but for `by`'s party, which moved it.
    pub(crate) async fn tell_coordinators_of_move(
        &self,
        daemon: &dyn Daemon,
        reparented: &Reparented,
        by: &SpaceId,
    ) {
        let coordination = daemon.coordination();
        let mut parties = Vec::new();
        for parent in [&reparented.from, &reparented.to] {
            let from = parent
                .as_ref()
                .map_or_else(SpaceId::root, |parent| parent.id.clone());
            match (coordination.party_from(daemon.coordination_daemon(), &from)).await {
                Ok(party) => parties.push(party),
                Err(error) => crate::log!("coordinator above {from} not found: {error:#}"),
            }
        }
        let space = &reparented.space;
        for party in told_parties(parties, by) {
            let about = About::space(&space.name, &space.id);
            let alert = NewAlert::shoal(
                AlertKind::SpaceReparented,
                about,
                told_coordinator(reparented),
            );
            let sent = coordination.alert_receiver(daemon.coordination_daemon(), party, alert);
            if let Err(error) = sent.await {
                crate::log!("reparent of {} not told: {error:#}", space.id);
            }
        }
    }
}

/// Whether a space below the moved one may run on another machine, as
/// `below_elsewhere` read it: a failed read may have missed one.
fn may_reach_elsewhere(below_elsewhere: &anyhow::Result<bool>) -> bool {
    !matches!(below_elsewhere, Ok(false))
}

/// The hub holds the request for a machine that is offline. A machine's
/// refusal is only logged, since the move stands.
async fn tell_moved(daemon: &dyn Daemon, machine: &Member, id: &SpaceId) {
    let moved = Operation::Approval(ApprovalMethod::PassOnMoved { moved: id.clone() });
    if let Err(error) = daemon.relay().tell_machine(machine, moved).await {
        crate::log!(
            "machine {} did not pass on the requests below {id}: {error:#}",
            machine.name
        );
    }
}

/// `parties`, each once, without the party of `by`.
fn told_parties(parties: Vec<Receiver>, by: &SpaceId) -> Vec<Receiver> {
    let mut told: Vec<Receiver> = Vec::new();
    for party in parties {
        let moved_it = party == Receiver::Here(by.clone());
        if !moved_it && !told.contains(&party) {
            told.push(party);
        }
    }
    told
}

/// Where a space is: below its parent, or at the top level.
fn place(parent: Option<&SpaceRef>) -> String {
    match parent {
        Some(parent) if !parent.id.is_root() => format!("below {}", parent.name),
        _ => "the top level".to_owned(),
    }
}

fn told_coordinator(reparented: &Reparented) -> String {
    format!(
        "Shoal moved {} and the spaces below it from {} to {}.",
        reparented.space.name,
        place(reparented.from.as_ref()),
        place(reparented.to.as_ref()),
    )
}

fn told_space(reparented: &Reparented) -> String {
    format!(
        "Shoal moved this space and the spaces below it from {} to {}. What it sends up \
         now goes to the spaces above it there.",
        place(reparented.from.as_ref()),
        place(reparented.to.as_ref()),
    )
}

#[cfg(test)]
mod tests;
