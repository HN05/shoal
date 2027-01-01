use std::fmt::Display;

use anyhow::Result;
use shoal_core::process::machine::hostname;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{alerts::AlertKind, events::ShoalEventDetails};
use shoal_store::{State, Write, journal};

use super::{Alerted, Recorded, insert};
use crate::alerts::{About, NewAlert, Refused, Sent};
use crate::signals::Wake;

pub fn owner_and(agents: &[SpaceId]) -> Vec<SpaceId> {
    (std::iter::once(SpaceId::root()))
        .chain(agents.iter().cloned())
        .collect()
}

pub fn work_stopped(
    work: impl Display,
    (id, named): (&SpaceId, impl Display),
    why: impl Display,
) -> NewAlert {
    let message = format!("Shoal stopped {work} in {named} on {}: {why}", hostname());
    NewAlert::shoal(AlertKind::WorkStopped, About::default(), message).also_of(id.clone())
}

pub fn tell_machine_in(
    tx: &Write<'_>,
    alert: &NewAlert,
    recipients: &[SpaceId],
    mut queue: impl FnMut(&SpaceId) -> Result<Result<Recorded, Refused>>,
) -> Result<(Sent, Alerted)> {
    let state = tx.state();
    if (alert.ongoing.as_ref()).is_none_or(|ongoing| ongoing.is_new(&state)) {
        journal::append_shoal(tx, &ShoalEventDetails::news(alert.kind, &alert.message))?;
    }
    let recipients = hearing(&state, alert, recipients);
    if let Some(ongoing) = &alert.ongoing
        && !recipients.is_empty()
    {
        ongoing.tell(tx, &recipients);
    }
    let (mut sent, mut alerted) = (Sent::default(), Alerted::default());
    for recipient in &recipients {
        if recipient.is_root() {
            let recorded = insert(tx, alert)?;
            sent.alerts.push(recorded.id);
            sent.user = true;
            alerted.user = recorded.new;
            continue;
        }
        match queue(recipient)? {
            Ok(queued) if queued.new => {
                sent.alerts.push(queued.id);
                alerted.wakes = alerted.wakes | Wake::Messages;
            }
            Ok(_) => {}
            Err(refused) => {
                crate::log!("the agent of {recipient} misses news of this machine: {refused}");
            }
        }
    }
    Ok((sent, alerted))
}

pub fn hearing(state: &State, alert: &NewAlert, recipients: &[SpaceId]) -> Vec<SpaceId> {
    let here = (recipients.iter())
        .filter(|space| space.is_root() || shoal_store::spaces::exists(state, space))
        .cloned()
        .collect();
    match &alert.ongoing {
        Some(ongoing) => ongoing.untold(state, here),
        None => here,
    }
}
