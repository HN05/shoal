use super::passing_on::PassingOn;
use crate::Spaces;
use crate::alerting::Alerting;
use crate::daemon::Daemon;
use crate::follow_ups::FollowUps;
use crate::model::Reparented;
use crate::notifications::AlertKind;
use anyhow::{Context, Result, ensure};
use backon::ExponentialBuilder;
use futures_util::future::join_all;
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    hub::Member,
    protocol::{ApprovalMethod, Operation},
};
use shoal_store::tree::Receiver;
use shoal_store::{Read, Write};
use std::time::Duration;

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
    /// Pass on the requests a move left, then end its record. Work that
    /// could not reach the hub or a machine keeps the record and wakes
    /// [`Self::keep_passing_on`], which tries it again.
    pub(crate) async fn pass_on_moved(&self, daemon: &dyn Daemon, passing: PassingOn) {
        if !self.passed_on(daemon, passing).await {
            self.signals.wake(Wake::MovedRequests.into());
        }
    }

    /// Pass on the requests that moves left, from the daemon's start, until
    /// each move's work is done.
    pub async fn keep_passing_on(&self, daemon: &dyn Daemon) {
        self.keep_passing_on_with(daemon, retries()).await;
    }

    pub(crate) async fn keep_passing_on_with(
        &self,
        daemon: &dyn Daemon,
        retries: ExponentialBuilder,
    ) {
        let mut delays = shoal_retry::Delays::new(retries);
        loop {
            if !self.pass_on_recorded(daemon).await {
                delays.reset();
                self.signals.moved_requests_woken().await;
                continue;
            }
            tokio::select! {
                () = self.signals.moved_requests_woken() => delays.reset(),
                () = tokio::time::sleep(delays.take()) => {}
            }
        }
    }

    /// Run the work of each recorded move once. True when some of it
    /// stays for later.
    pub(crate) async fn pass_on_recorded(&self, daemon: &dyn Daemon) -> bool {
        let mut left = false;
        for passing in super::passing_on::all(&self.store.state()) {
            left |= !self.passed_on(daemon, passing).await;
        }
        left
    }

    /// Whether the work of the move `passing` was done and its record ended.
    async fn passed_on(&self, daemon: &dyn Daemon, passing: PassingOn) -> bool {
        let id = passing.space_id.clone();
        if let Err(error) = self.pass_on_requests_below(daemon, &id).await {
            crate::log!("the requests below {id} pass on again later: {error:#}");
            return false;
        }
        let ended = (self.store)
            .write(move |tx| {
                super::passing_on::end(tx, &passing);
                Ok(())
            })
            .await;
        if let Err(error) = &ended {
            crate::log!("the record of the requests below {id} stays: {error:#}");
        }
        ended.is_ok()
    }

    /// Where a space below `id` runs on another machine, the spaces above
    /// the spaces below that one are read from the hub, so no machine, this
    /// one included, passes on before the hub lists where `id` went.
    async fn pass_on_requests_below(&self, daemon: &dyn Daemon, id: &SpaceId) -> Result<()> {
        let machines = match may_reach_elsewhere(&daemon.hub().below_elsewhere(id).await) {
            true => daemon.machines().other_machines().await,
            false => Vec::new(),
        };
        ensure!(
            machines.is_empty() || daemon.hub().listed(id).await,
            "the hub has not listed where {id} moved"
        );
        let coordination = daemon.coordination();
        let passed = coordination.pass_on_moved(daemon.coordination_daemon(), id);
        passed
            .await
            .context("the requests here were not passed on")?;
        let told = join_all((machines.iter()).map(|machine| tell_moved(daemon, machine, id)));
        told.await.into_iter().collect()
    }
}

/// The hub link may take a while to open after the daemon starts, and every
/// machine of the hub retries.
fn retries() -> ExponentialBuilder {
    ExponentialBuilder::new()
        .with_min_delay(Duration::from_secs(5))
        .with_max_delay(Duration::from_secs(10 * 60))
        .with_jitter()
}

/// A failed read may have missed one.
fn may_reach_elsewhere(below_elsewhere: &anyhow::Result<bool>) -> bool {
    !matches!(below_elsewhere, Ok(false))
}

async fn tell_moved(daemon: &dyn Daemon, machine: &Member, id: &SpaceId) -> Result<()> {
    let moved = Operation::Approval(ApprovalMethod::PassOnMoved { moved: id.clone() });
    let told = daemon.relay().tell_machine(machine, moved).await;
    told.with_context(|| format!("machine {} did not pass them on", machine.name))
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
