//! Shoal's message for the agent of one space, recorded in the transaction
//! of the change it reports.
use anyhow::Result;
use shoal_daemon_base::notifications::Alerted;
use shoal_daemon_base::signals::Wake;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::hub::{notices::Fallback, routing::Told};
use shoal_store::Write;

use super::{About, AlertKind, NewAlert};
use crate::{daemon::Records, log};

/// Queue Shoal's message for the agent of the space `id` on this machine,
/// or record it for the hub to carry to the machine that runs the space,
/// which takes `fallback` should that machine refuse it. None where the
/// space here refuses it, or this machine joined no network to carry it.
pub fn tell_space_in(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &SpaceId,
    kind: AlertKind,
    message: String,
    fallback: Fallback,
) -> Result<Option<Alerted>> {
    if shoal_store::spaces::exists(&tx.state(), id) {
        let alert = NewAlert::shoal(kind, About::default(), message);
        return match records.alerts().queue_alert_in(tx, id, &alert, false)? {
            Ok(queued) => Ok(Some(Alerted {
                wakes: match queued.new {
                    true => Wake::Messages.into(),
                    false => Default::default(),
                },
                user: false,
            })),
            Err(refused) => {
                log!("space {id} refused a message: {refused}");
                Ok(None)
            }
        };
    }
    let told = Told::message(id.clone(), kind, message);
    let wake = records.notices().record_event(tx, told, fallback)?;
    Ok(wake.map(|wake| Alerted {
        wakes: wake.into(),
        user: false,
    }))
}
