//! An alert that goes up the tree, recorded in the transaction of the
//! change it reports, as `docs/design/coordination.md` describes.
use anyhow::Result;
use shoal_daemon_base::notifications::{Alerted, Audience};
use shoal_daemon_base::signals::Wake;
use shoal_ids::{delivery_ids::DeliveryId, space_ids::SpaceId};
use shoal_protocol::files::SentFile;
use shoal_protocol::hub::{
    notices::Fallback,
    routing::{Onward, Told, ToldAbout, ToldRecord},
};
use shoal_store::tree::{self, Receiver, TrackedAgents};
use shoal_store::{Read, State, Write};

use super::{NewAlert, Sent};
use crate::{daemon::Records, follow_ups::FollowUps, notifications::Source};

/// An alert for the coordinator of the space it is about, or for space 0
/// when it is about none. `for_user` says space 0 takes it, which it then
/// also does if the coordinator's space goes before its agent reads it.
pub struct Up {
    pub alert: NewAlert,
    pub for_user: bool,
    pub source: Source,
}

/// Where an alert sent up from this machine goes.
#[derive(Debug, PartialEq, Eq)]
enum Route {
    Party(SpaceId),
    Elsewhere(Onward),
}

/// Send `up` to its coordinator in the caller's transaction, with
/// `agents`, those the daemon tracks, deciding where the tree's parties
/// are: queue it for an agent of this machine, record it for space 0, or
/// record it for the hub to pass up to another machine after commit. Space
/// 0 takes what its coordinator refuses, as when that coordinator's alerts
/// are full, and what no network can carry. A store failure fails the
/// caller's transaction.
pub fn send_up_in(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    up: Up,
) -> Result<(Sent, FollowUps)> {
    let (sent, alerted) = send_up_alerted(tx, records, agents, up)?;
    Ok((sent, alerted.into()))
}

/// Record `alert`, one of Shoal's, in the caller's transaction as
/// [`shoal_daemon_base::notifications::Notifications::record`] does: for
/// its [`Audience`], with `agents` those that run on this machine.
pub fn notify_in(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    alert: NewAlert,
) -> Result<(Sent, Alerted)> {
    match Audience::of(&alert) {
        Audience::Coordinator(source) => {
            let up = Up {
                alert,
                for_user: true,
                source,
            };
            send_up_alerted(tx, records, agents, up)
        }
        Audience::Machine => super::machine::tell_machine_in(tx, records, agents, &alert),
        Audience::User => to_user(tx, &alert, true),
    }
}

/// Send `up` as [`send_up_in`] does, for a subsystem that cannot hold
/// coordination's follow-ups and runs what follows the alert after its own
/// commit.
pub fn send_up_alerted(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    up: Up,
) -> Result<(Sent, Alerted)> {
    let route = match &up.alert.about.id {
        Some(id) => route(&tx.read(), id, up.source, agents)?,
        None => Route::Party(SpaceId::root()),
    };
    match route {
        Route::Party(party) => to_party(tx, records, &party, &up.alert, up.for_user),
        Route::Elsewhere(onward) => pass_up(tx, records, onward, &up.alert, up.for_user),
    }
}

/// Send `alert` to `receiver`, as [`send_up_in`] sends it once it found
/// the receiver: space 0 takes it as the user's.
pub fn alert_receiver_in(
    tx: &Write<'_>,
    records: &dyn Records,
    receiver: Receiver,
    alert: &NewAlert,
) -> Result<(Sent, FollowUps)> {
    let (sent, alerted) = match receiver {
        Receiver::Here(party) => to_party(tx, records, &party, alert, party.is_root())?,
        Receiver::Elsewhere(above) => {
            let onward = Onward {
                above,
                past_acting: false,
            };
            pass_up(tx, records, onward, alert, false)?
        }
    };
    Ok((sent, alerted.into()))
}

/// The party above the space `id` that an event from `source` reaches,
/// on this machine or past the first space above that this machine has
/// not. An agent's event in a space without an agent of its own comes from
/// its coordinator, which acts there, and goes on to the party above that
/// one.
fn route(db: &Read<'_>, id: &SpaceId, source: Source, agents: &TrackedAgents) -> Result<Route> {
    let (receiver, past_acting) = nearest_up(db, id, source, agents)?;
    Ok(match receiver {
        Receiver::Here(party) => Route::Party(party),
        Receiver::Elsewhere(above) => Route::Elsewhere(Onward { above, past_acting }),
    })
}

/// The receiver of one of Shoal's own events in the space `id`, which
/// [`send_up_alerted`] sends an alert from [`Source::Daemon`] to.
pub fn daemon_event_receiver(
    db: &Read<'_>,
    id: &SpaceId,
    agents: &TrackedAgents,
) -> Result<Receiver> {
    Ok(nearest_up(db, id, Source::Daemon, agents)?.0)
}

/// The receiver of an event from `source` that the space `id` sends up,
/// and whether it still goes past the party that acts in `id`.
pub(super) fn nearest_up(
    db: &Read<'_>,
    id: &SpaceId,
    source: Source,
    agents: &TrackedAgents,
) -> Result<(Receiver, bool)> {
    let nearest = tree::receiver_above(db, id, agents)?;
    let acted = source == Source::Agent && !crate::coordinators::has_running_agent(db, id, agents)?;
    tree::past_acting(db, nearest, agents, acted)
}

fn to_party(
    tx: &Write<'_>,
    records: &dyn Records,
    party: &SpaceId,
    alert: &NewAlert,
    for_user: bool,
) -> Result<(Sent, Alerted)> {
    if party.is_root() {
        return to_user(tx, alert, for_user);
    }
    match (records.alerts()).queue_alert_in(tx, party, alert, for_user)? {
        Ok(queued) => {
            let sent = Sent {
                alerts: vec![queued.id],
                ..Sent::default()
            };
            let alerted = match queued.new {
                true => Alerted {
                    wakes: Wake::Messages.into(),
                    user: false,
                },
                false => Alerted::default(),
            };
            Ok((sent, alerted))
        }
        Err(refused) => {
            crate::log!("space {party} refused an alert, so space 0 takes it: {refused}");
            to_user(tx, alert, for_user)
        }
    }
}

/// Space 0 takes only what is for the user.
pub(super) fn to_user(tx: &Write<'_>, alert: &NewAlert, for_user: bool) -> Result<(Sent, Alerted)> {
    if !for_user {
        return Ok((Sent::default(), Alerted::default()));
    }
    let recorded = crate::notifications::insert(tx, alert)?;
    let alerted = Alerted {
        user: recorded.new,
        ..Alerted::default()
    };
    let sent = Sent {
        alerts: vec![recorded.id],
        user: true,
        ..Sent::default()
    };
    Ok((sent, alerted))
}

/// A refusal on the other machine leaves the hub to give the user what is
/// for the user.
fn pass_up(
    tx: &Write<'_>,
    records: &dyn Records,
    onward: Onward,
    alert: &NewAlert,
    for_user: bool,
) -> Result<(Sent, Alerted)> {
    let Some(told) = told(&tx.state(), onward, alert, for_user) else {
        crate::log!("an alert passed up names no space, so space 0 takes it");
        return to_user(tx, alert, for_user);
    };
    let fallback = match for_user {
        true => Fallback::User,
        false => Fallback::Log,
    };
    match records.notices().record_event(tx, told, fallback)? {
        Some(wake) => {
            let sent = Sent {
                passed_up: true,
                ..Sent::default()
            };
            let alerted = Alerted {
                wakes: wake.into(),
                user: false,
            };
            Ok((sent, alerted))
        }
        None => {
            crate::log!("this machine joined no network to pass an alert up, so space 0 takes it");
            to_user(tx, alert, for_user)
        }
    }
}

/// `alert` as the machine of `onward` receives it, with the records of the
/// files this machine keeps and those another machine relayed; none for an
/// alert that names no space.
fn told(state: &State, onward: Onward, alert: &NewAlert, for_user: bool) -> Option<Told> {
    let (Some(name), Some(id)) = (&alert.about.name, &alert.about.id) else {
        return None;
    };
    let kept = (alert.attachments.iter())
        .filter_map(|path| shoal_store::space_files::file_at(state, path))
        .map(|file| file.sent());
    let files: Vec<SentFile> = kept.chain(alert.relayed.iter().cloned()).collect();
    Some(Told {
        above: onward.above,
        about: Some(ToldAbout {
            space: id.clone(),
            name: name.clone(),
        }),
        for_user,
        exact: false,
        past_acting: onward.past_acting,
        record: ToldRecord::Alert {
            kind: alert.kind,
            message: alert.whole_message(),
            files,
            wakes: alert.wakes,
        },
        delivery: DeliveryId::generate(),
    })
}

#[cfg(test)]
mod tests;
