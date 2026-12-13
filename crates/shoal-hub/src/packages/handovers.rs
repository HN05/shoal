use anyhow::Result;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::hub::packages::Departure;
use tokio::sync::watch;

use crate::{Hub, daemon::Daemon, log};
use decide::{Event, Step};
pub(crate) use records::Handover;
#[cfg(test)]
pub(crate) use records::samples as handover_samples;

#[derive(Default)]
pub(crate) struct Handovers {
    changes: watch::Sender<u64>,
}

impl Handovers {
    pub(crate) fn watch(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    pub(crate) fn changed(&self) {
        self.changes.send_modify(|changes| *changes += 1);
    }
}

impl Hub {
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

    pub(in crate::packages) async fn record_handover(
        &self,
        (from, space): (&MemberId, &SpaceId),
        event: Event,
    ) -> Result<Step> {
        let (from, space) = (from.clone(), space.clone());
        let (step, follow_ups) = (self.store)
            .write(move |tx| records::change(tx, (&from, &space), event))
            .await?;
        self.follow_up(follow_ups);
        Ok(step)
    }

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
