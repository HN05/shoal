//! Moving a removed space's record to another machine joined to the same
//! hub.
use anyhow::{Result, anyhow, bail};

use super::{Steps, joined};
use crate::{caller::Caller, protocol::operations::Step};
use shoal_core::transfer::{
    Carrying, MachineDestination, Manifest, MoveSettled, RecordArrival, RemovedDelivery, SpaceMoved,
};
use shoal_ids::{move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::model::RemovedSpace;
use shoal_protocol::space_names::SpaceSelector;

/// Move the record of the removed space `space`, with the records
/// `carrying` carries of the spaces its removal took, to the joined machine
/// `destination` names, and settle at the hub an arrival that machine could
/// not report. `steps` hears how far it got. Each record the move may have
/// taken stays recorded as settling, which keeps its restore here from
/// opening it before the hub settles it.
pub(super) async fn move_to_machine(
    caller: Caller<'_>,
    space: &RemovedSpace,
    destination: &MachineDestination,
    carrying: &Carrying,
    steps: &impl Steps,
) -> Result<SpaceMoved> {
    let paths = caller.paths;
    let selector = SpaceSelector::id(&space.space_id);
    steps.reached(Step::MoveDelivering).await;
    let ticket = MoveTicket::generate();
    let delivering = crate::client::transfer::deliver_removed(
        paths,
        selector.clone(),
        destination.clone(),
        carrying.clone(),
        ticket.clone(),
    );
    let RemovedDelivery { exported, arrival } = delivering.await?;
    let machine = &destination.machine;
    match arrival {
        RecordArrival::Recorded => {}
        RecordArrival::Refused { error } => {
            bail!(
                "machine {machine} rejected the transfer. The source machine still holds the record: {error}"
            )
        }
        RecordArrival::Unknown { error } => {
            let carried = carried_ids(&exported.manifest);
            let records = (&selector, carried);
            settle(
                caller,
                records,
                (destination, &ticket),
                anyhow!(error),
                steps,
            )
            .await?
        }
    }
    Ok(SpaceMoved {
        id: space.space_id.clone(),
        name: space.name.clone(),
        ticket: None,
        manifest: Some(exported.manifest),
        file: None,
        removal: None,
        arrived: None,
        warnings: exported.warnings,
    })
}

/// The IDs of the spaces whose records the package `manifest` carries.
fn carried_ids(manifest: &Manifest) -> Vec<SpaceId> {
    (manifest.carried.iter())
        .map(|carried| carried.space.record.space_id.clone())
        .collect()
}

/// Settle at the hub the move `ticket` of the record of the removed space
/// `selector` names, with the records `carried`, to the joined machine
/// `destination`, whose arrival `error` left unknown. Once the hub says that
/// machine claimed it, this machine forgets it, with each carried record it
/// claimed. Otherwise it stays here.
async fn settle(
    caller: Caller<'_>,
    (selector, carried): (&SpaceSelector, Vec<SpaceId>),
    (destination, ticket): (&MachineDestination, &MoveTicket),
    error: anyhow::Error,
    steps: &impl Steps,
) -> Result<()> {
    let paths = caller.paths;
    let ask = || {
        let (machine, ticket) = (destination.selector().to_owned(), ticket.clone());
        let (space, carried) = (selector.clone(), carried.clone());
        crate::client::transfer::settle_removed_move(paths, space, carried, machine, ticket)
    };
    let meanwhile = "the record remains on the source machine";
    match joined::ask_hub(ask, &error, meanwhile, steps).await? {
        MoveSettled::Arrived => {
            super::warn(&format!(
                "warning: {error:#}; the hub confirmed that machine {} now holds the record",
                destination.machine
            ));
            Ok(())
        }
        MoveSettled::Kept => Err(error.context("the record remains on the source machine")),
    }
}
