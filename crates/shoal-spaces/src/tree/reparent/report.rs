use crate::Spaces;
use crate::alerting::Alerting;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::model::Reparented;
use crate::notifications::AlertKind;
use anyhow::Result;
use futures_util::future::join_all;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
    protocol::{ApprovalMethod, Operation},
};
use shoal_store::tree::Receiver;
use shoal_store::{Read, Write};

/// Tell the moved space's agent of a move in its write, and the
/// coordinators the space left and gained but the party `by` that moved
/// it, each once.
pub(super) fn tell_of_move(
    tx: &Write<'_>,
    alerting: &Alerting,
    reparented: &Reparented,
    by: &SpaceId,
) -> Result<FollowUps> {
    if !reparented.changed {
        return Ok(FollowUps::default());
    }
    let space = &reparented.space;
    let kind = AlertKind::SpaceReparented;
    let agent = NewAlert::shoal(kind, About::default(), told_space(reparented));
    let told = alerting.tell_agent(tx, &space.id, &agent)?;
    let parties = coordinators(&tx.read(), alerting, reparented)?;
    let about = About::space(&space.name, &space.id);
    let coordinator = NewAlert::shoal(kind, about, told_coordinator(reparented));
    (told_parties(parties, by).into_iter()).try_fold(told, |told, party| {
        Ok(told.and(alerting.alert_receiver(tx, party, &coordinator)?))
    })
}

/// The coordinators of the space's old and new places, as the move left
/// the tree.
fn coordinators(
    db: &Read<'_>,
    alerting: &Alerting,
    reparented: &Reparented,
) -> Result<Vec<Receiver>> {
    let agents = alerting.agents(db.state());
    [&reparented.from, &reparented.to]
        .into_iter()
        .map(|parent| shoal_coordination::alerts::party_from_in(db, &parent.id, &agents))
        .collect()
}

impl Spaces {
    /// Where a space below `id` runs on another machine, the spaces above it
    /// are read from the hub, so the machines pass on once the hub lists where
    /// `id` went.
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
}

/// A failed read may have missed one.
fn may_reach_elsewhere(below_elsewhere: &anyhow::Result<bool>) -> bool {
    !matches!(below_elsewhere, Ok(false))
}

/// A machine's refusal is only logged, since the move stands.
async fn tell_moved(daemon: &dyn Daemon, machine: &Member, id: &SpaceId) {
    let moved = Operation::Approval(ApprovalMethod::PassOnMoved { moved: id.clone() });
    if let Err(error) = daemon.relay().tell_machine(machine, moved).await {
        crate::log!(
            "machine {} did not pass on the requests below {id}: {error:#}",
            machine.name
        );
    }
}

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

fn told_coordinator(reparented: &Reparented) -> String {
    format!(
        "Shoal moved {} and the spaces below it from {} to {}.",
        reparented.space.name,
        reparented.from.place_below(),
        reparented.to.place_below(),
    )
}

fn told_space(reparented: &Reparented) -> String {
    format!(
        "Shoal moved this space and the spaces below it from {} to {}. What it sends up \
         now goes to the spaces above it there.",
        reparented.from.place_below(),
        reparented.to.place_below(),
    )
}

#[cfg(test)]
mod tests;
