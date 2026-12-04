//! The hub's side of a space leaving a machine, handed over as its user
//! walks away or pauses it, or taken over. The store records each one as an
//! operation, which [`records`] holds and [`decide`] moves; [`taking`]
//! takes a hand-over, [`continuing`] continues it elsewhere, [`claims`]
//! takes a space over, and [`returning`] hears its machine come back.
use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::packages::Departure;
use tokio::sync::watch;

use crate::{Hub, daemon::Daemon, log};
use decide::{Event, Step};
pub(crate) use records::Handover;
#[cfg(test)]
pub(crate) use records::samples as handover_samples;

/// What wakes the work that waits on the hub's hand-overs, each time the
/// store records a change of one. The hand-overs themselves are in the
/// store.
#[derive(Default)]
pub(crate) struct Handovers {
    changes: watch::Sender<u64>,
}

impl Handovers {
    /// Changes each time a hand-over changes.
    pub(crate) fn watch(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    /// Wake what waits on the hand-overs, one of which changed.
    pub(crate) fn changed(&self) {
        self.changes.send_modify(|changes| *changes += 1);
    }
}

impl Hub {
    /// Record what `event` does to the hand-over of `space` from `from`,
    /// which nothing waits for, logging a failure.
    pub(in crate::packages) async fn hear_handover(
        &self,
        from: &MemberId,
        space: &SpaceId,
        event: Event,
    ) {
        if let Err(error) = self.record_handover((from, space), event).await {
            log!("hub: could not record the hand-over of space {space}: {error:#}");
        }
    }

    /// Record what `event` does to the hand-over of `space` from `from`, and
    /// what it does.
    pub(in crate::packages) async fn record_handover(
        &self,
        (from, space): (&MemberId, &SpaceId),
        event: Event,
    ) -> Result<Step> {
        let (from, space) = (from.clone(), space.clone());
        let step = (self.store)
            .write(move |tx| records::change(tx, (&from, &space), event))
            .await?;
        // Waking on a step that changed nothing would have its own waiter,
        // such as a lost answer's, ask again at once.
        if step != Step::Unchanged {
            self.handovers.changed();
        }
        Ok(step)
    }

    /// What the user reads of the space `id`, which left the machine
    /// `from` for `departure` and did not continue on the machine `to`,
    /// failing with `error`.
    pub(in crate::packages) async fn failed_message(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        (from, to): (&MemberId, &MemberId),
        departure: Departure,
        error: &anyhow::Error,
    ) -> String {
        let to = self.member_name(daemon, to).await;
        let from = self.member_name(daemon, from).await;
        let space = self.shown_space(id).await;
        let (left, back) = match departure {
            Departure::HandedOver => (
                format!("which machine {from} handed over"),
                format!("where shoal resume {space} continues it once that machine is back"),
            ),
            Departure::WentDark => (
                format!("which the hub took over from machine {from} while it was away"),
                "where it goes on once that machine is back".to_owned(),
            ),
        };
        format!(
            "Space {space}, {left}, did not continue on machine {to}: {error:#}; it stays on {from}, {back}, while shoal restore {space} takes it over from the hub's package meanwhile"
        )
    }

    /// The name of the machine `member`, its ID where the hub lists none.
    pub(crate) async fn member_name(&self, daemon: &dyn Daemon, member: &MemberId) -> String {
        match self.hub_machine(daemon, member).await {
            Ok(machine) => machine.name,
            Err(_) => member.to_string(),
        }
    }
}

pub(crate) mod claims;
mod continuing;
pub(crate) mod decide;
pub(crate) mod records;
mod returning;
mod taking;
#[cfg(test)]
mod tests;
