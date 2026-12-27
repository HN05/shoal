//! Letting go of the machines that left the network with an alert's copy
//! unread: none of them returns it, and no withdrawal reaches them.
use std::time::Duration;

use anyhow::Result;
use shoal_daemon_base::alerts::sharing;
use shoal_ids::member_ids::MemberId;
use shoal_protocol::hub::Member;
use shoal_store::State;

use crate::{Coordination, daemon::Daemon, log};

const CHECK_INTERVAL: Duration = Duration::from_secs(60 * 60);

/// The machines this machine shares a network with, none without a network.
pub(super) struct Network(Vec<Member>);

impl Network {
    /// Fails when the hub cannot be asked, which says nothing about who left.
    pub(super) async fn read(daemon: &dyn Daemon) -> Result<Self> {
        let view = daemon.hub().repositories_view().await?;
        Ok(Self(
            view.map(|view| view.directory.machines).unwrap_or_default(),
        ))
    }

    /// The machine `id`, unless it left.
    pub(super) fn machine(&self, id: &MemberId) -> Option<&Member> {
        self.0.iter().find(|machine| machine.id == *id)
    }
}

/// A machine that may have the alert at `place` unread.
struct Awaited {
    place: i64,
    machine: MemberId,
}

impl Coordination {
    /// Release each alert numbered here from the machines that left the
    /// network.
    pub async fn keep_releasing_departed(&self, daemon: &dyn Daemon) {
        let mut checks = tokio::time::interval(CHECK_INTERVAL);
        checks.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            checks.tick().await;
            if let Err(error) = self.release_departed(daemon).await {
                log!("alerts of machines that left are released later: {error:#}");
            }
        }
    }

    async fn release_departed(&self, daemon: &dyn Daemon) -> Result<()> {
        let awaited = awaited(&self.store.state());
        if awaited.is_empty() {
            return Ok(());
        }
        let network = Network::read(daemon).await?;
        let departed =
            (awaited.into_iter()).filter(|awaited| network.machine(&awaited.machine).is_none());
        for Awaited { place, machine } in departed {
            let _releasing = self.claims.alert_copies(place).await?;
            self.returned_from(place, machine, Vec::new()).await;
        }
        Ok(())
    }
}

fn awaited(state: &State) -> Vec<Awaited> {
    (sharing::awaiting_machines(state).into_iter())
        .flat_map(|kept| {
            let machines = kept.sent_elsewhere().map(|(_, machines)| machines);
            (machines.into_iter().flatten()).map(|machine| Awaited {
                place: kept.seq,
                machine: machine.clone(),
            })
        })
        .collect()
}
