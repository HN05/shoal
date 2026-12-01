//! Moving a removed space's record to another joined machine, as a move's
//! package goes. This machine forgets each record that machine claimed. A
//! record whose claim the destination could not report is settled at the
//! hub, and one it did not claim stays here. A claim on each record keeps
//! its restore here from running while it moves.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::{model::RemovedSpace, space_names::SpaceSelector};

use crate::{
    refusal::{Reason, Refusal},
    transfer::{
        Carrying, ImportedMove, MachineDestination, Manifest, MoveSettled, RecordArrival,
        RemovedDelivery,
    },
};

impl Spaces {
    /// Also carries the records of the spaces its removal took that
    /// `carrying` carries. The destination records them as removed, its
    /// claims carrying `ticket`, and this machine forgets those it claimed.
    /// The records stay while its claim is unknown.
    pub async fn deliver_removed(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        destination: &MachineDestination,
        carrying: &Carrying,
        ticket: &MoveTicket,
    ) -> Result<RemovedDelivery> {
        let id = removed_id(selector)?;
        let _record = self.claim_removal_records([&id]).await?;
        let mut exported = self
            .export_removed_moving(daemon, selector, carrying)
            .await?;
        let _carried = self.lock_carried_records(&exported.manifest).await?;
        let delivered =
            (self.deliver_package(daemon, &id, destination, (Some(ticket), true))).await;
        self.discard_staged_package(&id);
        let machine = (destination.machine.as_str(), ticket);
        let (arrival, warnings) = self
            .record_arrival(daemon, &exported.manifest, machine, delivered)
            .await?;
        exported.warnings.extend(warnings);
        Ok(RemovedDelivery { exported, arrival })
    }

    /// For a move whose arrival the destination could not report. Forgets
    /// here each record that machine claimed, and returns how the hub
    /// settled the space's own. Fails while the hub cannot be asked,
    /// forgetting none.
    pub async fn settle_removed_move(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        carried: &[SpaceId],
        machine: &str,
        ticket: &MoveTicket,
    ) -> Result<MoveSettled> {
        let id = removed_id(selector)?;
        let _held = (self.claim_removal_records(std::iter::once(&id).chain(carried))).await?;
        // Nothing to settle is left of a record that went meanwhile.
        if let Err(gone) = self.removed_space(selector).await {
            return Err(Refusal::new(Reason::NotFound, format!("{gone:#}")).into());
        }
        let (machine, _) = daemon.machines().named_machine(machine).await?;
        let mut claimed = Vec::new();
        for record in std::iter::once(&id).chain(carried) {
            if (daemon.claims().settle_move(record, &machine.id, ticket)).await? {
                claimed.push(record.clone());
            }
        }
        // The destination claims the space's own record before any other.
        if !claimed.contains(&id) {
            return Ok(MoveSettled::Kept);
        }
        self.forget_moved_records(claimed).await?;
        Ok(MoveSettled::Arrived)
    }

    /// Only those still here. None is restored while they move.
    async fn lock_carried_records(&self, manifest: &Manifest) -> Result<Claim> {
        let ids = carried_records(manifest).map(|record| &record.space_id);
        let claim = self.claim_removal_records(ids).await?;
        for record in carried_records(manifest) {
            let id = &record.space_id;
            (self.removed_space(&SpaceSelector::id(id)).await).with_context(|| {
                format!("{} was restored meanwhile, so nothing moved", record.name)
            })?;
        }
        Ok(claim)
    }

    /// Claim the removal records of `ids`, once no restore or move here
    /// claims any of them.
    pub(crate) async fn claim_removal_records(
        &self,
        ids: impl IntoIterator<Item = &SpaceId>,
    ) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::RemovalRecord, ids);
        self.claims.take(wanted).await
    }

    /// Runs once this machine forgot the records that machine claimed. Warns
    /// for each carried record that stays here.
    async fn record_arrival(
        &self,
        daemon: &dyn Daemon,
        manifest: &Manifest,
        (machine, ticket): (&str, &MoveTicket),
        delivered: Result<ImportedMove>,
    ) -> Result<(RecordArrival, Vec<String>)> {
        let arrival = match delivered {
            Ok(ImportedMove::Recorded { carried } | ImportedMove::Arrived { carried, .. }) => {
                let moved = (manifest, carried.as_slice());
                let warnings = self
                    .forget_arrived(daemon, moved, (machine, ticket))
                    .await?;
                return Ok((RecordArrival::Recorded, warnings));
            }
            Ok(ImportedMove::Refused { error }) => RecordArrival::Refused { error },
            Ok(ImportedMove::Failed { error }) => RecordArrival::Unknown {
                error: format!("recording it on machine {machine} failed: {error}"),
            },
            Err(error) => RecordArrival::Unknown {
                error: format!("machine {machine} did not say whether it took it: {error:#}"),
            },
        };
        Ok((arrival, Vec::new()))
    }

    /// Its own and those it lists in `recorded`, and each other carried record
    /// the hub says it claimed with `ticket`, as when the answer to its claim
    /// never came there. Warns for each that stays here.
    async fn forget_arrived(
        &self,
        daemon: &dyn Daemon,
        (manifest, recorded): (&Manifest, &[SpaceId]),
        (machine, ticket): (&str, &MoveTicket),
    ) -> Result<Vec<String>> {
        let mut forgotten = vec![manifest.space.record.space_id.clone()];
        let mut warnings = Vec::new();
        let unlisted =
            carried_records(manifest).filter(|record| !recorded.contains(&record.space_id));
        for record in unlisted {
            match self.claimed_at_hub(daemon, &record.space_id, machine, ticket).await {
                Ok(true) => forgotten.push(record.space_id.clone()),
                Ok(false) => warnings.push(format!(
                    "the record of {} stays here, since machine {machine} recorded none of it",
                    record.name
                )),
                Err(error) => warnings.push(format!(
                    "the record of {} stays here, and the hub cannot say whether machine {machine} has it too: {error:#}",
                    record.name
                )),
            }
        }
        forgotten.extend(recorded.iter().cloned());
        self.forget_moved_records(forgotten).await?;
        Ok(warnings)
    }

    /// As the hub settles it, which refuses that claim from then on when it
    /// did not.
    async fn claimed_at_hub(
        &self,
        daemon: &dyn Daemon,
        id: &SpaceId,
        machine: &str,
        ticket: &MoveTicket,
    ) -> Result<bool> {
        let (machine, _) = daemon.machines().named_machine(machine).await?;
        daemon.claims().settle_move(id, &machine.id, ticket).await
    }
}

/// Only its ID can name a removed space.
fn removed_id(selector: &SpaceSelector) -> Result<SpaceId> {
    match selector.given_id() {
        Some(id) => Ok(id.clone()),
        None => bail!(
            "no restorable space {selector}; a removed space has no number, so select it by its ID"
        ),
    }
}

fn carried_records(manifest: &Manifest) -> impl Iterator<Item = &RemovedSpace> {
    manifest.carried.iter().map(|carried| &carried.space.record)
}
