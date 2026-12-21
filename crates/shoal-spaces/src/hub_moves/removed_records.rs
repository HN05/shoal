//! A claim on each record keeps its restore here from running while a request
//! moves it, and a restore between requests settles it first.
use crate::Spaces;
use crate::daemon::Daemon;
use anyhow::{Context as _, Result, bail};
use shoal_daemon_base::claims::{Claim, ClaimKind, Wanted};
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::{hub::Member, model::RemovedSpace, space_names::SpaceSelector};

use crate::{
    refusal::{Reason, Refusal},
    removed_operations,
    transfer::{
        Carrying, ImportedMove, MachineDestination, Manifest, MoveSettled, RecordArrival,
        RemovedDelivery,
    },
};

impl Spaces {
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
        let moving = moved_records(&exported.manifest);
        let receiver = self.prepare_record_move(daemon, &moving, destination).await;
        let receiver = match receiver {
            Ok(receiver) => receiver,
            Err(error) => {
                self.discard_staged_package(&id);
                return Err(error);
            }
        };
        let machine = (&receiver, ticket);
        self.record_moving(&moving, machine).await?;
        let delivery = super::delivering::Delivery::Removed {
            record: &exported.manifest.space.record,
            ticket,
        };
        let delivered = self.deliver_package(daemon, destination, delivery).await;
        self.discard_staged_package(&id);
        let (arrival, warnings) = self
            .record_arrival(daemon, &exported.manifest, machine, delivered)
            .await?;
        match &arrival {
            RecordArrival::Recorded => {}
            RecordArrival::Refused { .. } => self.records_stay(&moving, ticket).await?,
            RecordArrival::Unknown { .. } => self.records_settling(&moving, ticket).await?,
        }
        exported.warnings.extend(warnings);
        Ok(RemovedDelivery { exported, arrival })
    }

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
        let (mut claimed, mut kept) = (Vec::new(), Vec::new());
        for record in std::iter::once(&id).chain(carried) {
            match (daemon.claims().settle_move(record, &machine.id, ticket)).await? {
                true => claimed.push(record.clone()),
                false => kept.push(record.clone()),
            }
        }
        self.records_stay(&kept, ticket).await?;
        // The destination claims the space's own record before any other.
        let settled = match claimed.contains(&id) {
            true => MoveSettled::Arrived,
            false => MoveSettled::Kept,
        };
        self.forget_moved_by(claimed, ticket).await?;
        Ok(settled)
    }

    /// Records the move before the package leaves.
    async fn record_moving(
        &self,
        ids: &[SpaceId],
        (machine, ticket): (&Member, &MoveTicket),
    ) -> Result<()> {
        let moved = removed_operations::RecordMove {
            ticket: ticket.clone(),
            machine: machine.name.clone(),
            member: machine.id.clone(),
        };
        let ids = ids.to_vec();
        (self.store)
            .write(move |tx| {
                for id in &ids {
                    removed_operations::delivering(tx, id, &moved);
                }
                Ok(())
            })
            .await
    }

    async fn prepare_record_move(
        &self,
        daemon: &dyn Daemon,
        ids: &[SpaceId],
        destination: &MachineDestination,
    ) -> Result<Member> {
        self.settle_earlier_moves(daemon, ids).await?;
        let receiver = self
            .receiving_machine(daemon, destination.selector())
            .await?;
        daemon.hub().report_removals(ids).await?;
        Ok(receiver)
    }

    /// Settles before another move starts: a record another machine may have
    /// taken moves nowhere else. The caller holds the records' claims.
    async fn settle_earlier_moves(&self, daemon: &dyn Daemon, ids: &[SpaceId]) -> Result<()> {
        for id in ids {
            self.settle_record_moves(daemon, id).await?;
        }
        Ok(())
    }

    /// A record whose move ended meanwhile stays: a later move may have brought
    /// the space's record back here.
    async fn forget_moved_by(&self, ids: Vec<SpaceId>, ticket: &MoveTicket) -> Result<()> {
        let ticket = ticket.clone();
        (self.store)
            .write(move |tx| {
                for id in &ids {
                    if removed_operations::moves(&tx.state(), id, &ticket)? {
                        crate::restore::records::forget_moved(tx, id)?;
                    }
                }
                Ok(())
            })
            .await
    }

    async fn records_settling(&self, ids: &[SpaceId], ticket: &MoveTicket) -> Result<()> {
        let (ids, ticket) = (ids.to_vec(), ticket.clone());
        (self.store)
            .write(move |tx| {
                for id in &ids {
                    removed_operations::settling(tx, id, &ticket)?;
                }
                Ok(())
            })
            .await
    }

    async fn records_stay(&self, ids: &[SpaceId], ticket: &MoveTicket) -> Result<()> {
        let (ids, ticket) = (ids.to_vec(), ticket.clone());
        (self.store)
            .write(move |tx| {
                for id in &ids {
                    removed_operations::finish_move(tx, id, &ticket)?;
                }
                Ok(())
            })
            .await
    }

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

    pub(crate) async fn claim_removal_records(
        &self,
        ids: impl IntoIterator<Item = &SpaceId>,
    ) -> Result<Claim> {
        let wanted = Wanted::exclusive(ClaimKind::RemovalRecord, ids);
        self.claims.take(wanted).await
    }

    async fn record_arrival(
        &self,
        daemon: &dyn Daemon,
        manifest: &Manifest,
        (machine, ticket): (&Member, &MoveTicket),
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
                error: format!("recording it on machine {} failed: {error}", machine.name),
            },
            Err(error) => RecordArrival::Unknown {
                error: format!(
                    "machine {} did not say whether it took it: {error:#}",
                    machine.name
                ),
            },
        };
        Ok((arrival, Vec::new()))
    }

    async fn forget_arrived(
        &self,
        daemon: &dyn Daemon,
        (manifest, recorded): (&Manifest, &[SpaceId]),
        (machine, ticket): (&Member, &MoveTicket),
    ) -> Result<Vec<String>> {
        let mut forgotten = vec![manifest.space.record.space_id.clone()];
        let mut warnings = Vec::new();
        let unlisted =
            carried_records(manifest).filter(|record| !recorded.contains(&record.space_id));
        let (mut kept, mut unsettled) = (Vec::new(), Vec::new());
        for record in unlisted {
            match (daemon.claims())
                .settle_move(&record.space_id, &machine.id, ticket)
                .await
            {
                Ok(true) => forgotten.push(record.space_id.clone()),
                Ok(false) => {
                    kept.push(record.space_id.clone());
                    warnings.push(format!(
                        "the record of {} stays here, since machine {} recorded none of it",
                        record.name, machine.name
                    ));
                }
                Err(error) => {
                    unsettled.push(record.space_id.clone());
                    warnings.push(format!(
                        "the record of {} stays here until the hub says whether machine {} has it too: {error:#}",
                        record.name, machine.name
                    ));
                }
            }
        }
        forgotten.extend(recorded.iter().cloned());
        self.forget_moved_by(forgotten, ticket).await?;
        self.records_stay(&kept, ticket).await?;
        self.records_settling(&unsettled, ticket).await?;
        Ok(warnings)
    }
}

fn removed_id(selector: &SpaceSelector) -> Result<SpaceId> {
    match selector.given_id() {
        Some(id) => Ok(id.clone()),
        None => bail!(
            "cannot restore {selector} by number. Run shoal restore to find the removed space's ID"
        ),
    }
}

fn carried_records(manifest: &Manifest) -> impl Iterator<Item = &RemovedSpace> {
    manifest.carried.iter().map(|carried| &carried.space.record)
}

fn moved_records(manifest: &Manifest) -> Vec<SpaceId> {
    let own = std::iter::once(&manifest.space.record);
    (own.chain(carried_records(manifest)))
        .map(|record| record.space_id.clone())
        .collect()
}
