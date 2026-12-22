use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, AlertKind, NewAlert},
    log,
};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::issue::Worker;
use shoal_store::{
    Read, Write,
    tree::{Receiver, TrackedAgents},
};

use super::Sharing;
use crate::{daemon::Records, follow_ups::FollowUps};

/// The new link of the space `id` to `url`, which `others` work too.
pub(super) struct Overlap<'a> {
    pub id: &'a SpaceId,
    pub url: &'a ItemRef,
    pub others: Vec<Worker>,
    pub sharing: &'a Sharing,
}

#[derive(Debug, Clone)]
struct Party {
    worker: Worker,
    coordinator: Receiver,
}

/// One alert about an overlap.
#[derive(Debug)]
enum Notice {
    /// For the agent of the space, which reads it once it runs.
    Space(SpaceId, String),
    /// For the coordinator of the space `About` names, or else the user.
    Coordinator(About, String),
}

impl Sharing {
    fn cause(&self) -> &'static str {
        match self {
            Self::Asked(_) => "took it on with --yes",
            Self::Carried { .. } => "brought it back through a restore or a move",
        }
    }

    fn carried_prs(&self) -> &[ItemRef] {
        match self {
            Self::Asked(_) => &[],
            Self::Carried { prs } => prs,
        }
    }
}

/// Record the alerts of `overlap` in the transaction of its link. Sibling
/// agents cannot reach each other, so each side's coordinator, or else the
/// user, hears of it too.
pub(super) fn tell(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    overlap: Overlap<'_>,
) -> Result<FollowUps> {
    let url = overlap.url;
    let notices = notices(&tx.read(), records, agents, overlap)?;
    let mut follow_ups = FollowUps::default();
    for notice in notices {
        follow_ups = follow_ups.and(record(tx, records, agents, url, notice)?);
    }
    Ok(follow_ups)
}

fn notices(
    read: &Read<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    overlap: Overlap<'_>,
) -> Result<Vec<Notice>> {
    let Overlap {
        id,
        url,
        others,
        sharing,
    } = overlap;
    let mut claimer = super::workers::space_worker(read, id)?;
    for pr in sharing.carried_prs() {
        if !claimer.prs.contains(pr) {
            claimer.prs.push(pr.clone());
        }
    }
    let claimer = party(read, records, agents, claimer)?;
    let mut notices = Vec::new();
    for other in others {
        let other = party(read, records, agents, other)?;
        notices.extend(pair_notices(url, &claimer, &other, sharing.cause()));
    }
    Ok(notices)
}

/// A coordinator both sides share hears of the pair once.
fn pair_notices(url: &ItemRef, claimer: &Party, other: &Party, cause: &str) -> Vec<Notice> {
    let (me, them) = (&claimer.worker, &other.worker);
    let pair = format!("{me} and {them} both work {url}; {me} {cause}.");
    let mut notices = vec![
        Notice::Space(
            me.id.clone(),
            format!("{them} also works {url}; this space {cause}."),
        ),
        Notice::Space(
            them.id.clone(),
            format!("{me} now also works {url}; it {cause}."),
        ),
        Notice::Coordinator(about(me), pair.clone()),
    ];
    if claimer.coordinator != other.coordinator {
        notices.push(Notice::Coordinator(about(them), pair));
    }
    notices
}

fn record(
    tx: &Write<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    url: &ItemRef,
    notice: Notice,
) -> Result<FollowUps> {
    let kind = AlertKind::IssueShared;
    let alerted = match notice {
        Notice::Space(id, message) => {
            let alert = NewAlert::shoal(kind, About::default(), message);
            match records.alerts().offer_alert_in(tx, &id, &alert)? {
                Ok(alerted) => alerted,
                Err(refused) => {
                    log!("space {id} was not told that it shares {url}: {refused}");
                    return Ok(FollowUps::default());
                }
            }
        }
        Notice::Coordinator(about, message) => {
            let alert = NewAlert::shoal(kind, about, message);
            records
                .alerts()
                .tell_coordinator_in(tx, agents, &alert, true)?
        }
    };
    Ok(FollowUps::alerted(alerted))
}

fn about(worker: &Worker) -> About {
    About::space(&worker.name, &worker.id)
}

fn party(
    read: &Read<'_>,
    records: &dyn Records,
    agents: &TrackedAgents,
    worker: Worker,
) -> Result<Party> {
    let coordinator = records.alerts().coordinator_of(read, &worker.id, agents)?;
    Ok(Party {
        worker,
        coordinator,
    })
}

#[cfg(test)]
mod tests;
