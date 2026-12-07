//! Telling both sides when a space comes to work an issue that other spaces
//! work. Sibling agents cannot reach each other, so each side's coordinator,
//! or else the user, hears of it too.
use anyhow::Result;
use shoal_daemon_base::{
    alerts::{About, AlertKind},
    log,
};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::issue::Worker;
use shoal_store::tree::Receiver;

use super::Sharing;
use crate::{Links, daemon::Daemon, follow_ups::Overlap};

/// A space that works the issue, with where coordination sends its
/// events: none for the user.
struct Party {
    worker: Worker,
    route: Receiver,
}

impl Sharing {
    /// What the claiming space did, as the alerts say it.
    fn cause(&self) -> &'static str {
        match self {
            Self::Asked(_) => "took it on with --yes",
            Self::Carried { .. } => "brought it back through a restore or a move",
        }
    }

    /// The PRs the claiming space carries that its records lack yet.
    fn carried_prs(&self) -> &[ItemRef] {
        match self {
            Self::Asked(_) => &[],
            Self::Carried { prs } => prs,
        }
    }
}

impl Links {
    /// Tell the space of `overlap`, which just took on its issue, and each
    /// of the others that work it, with their coordinators.
    pub(crate) async fn tell_overlaps(&self, daemon: &dyn Daemon, overlap: &Overlap) {
        let Overlap {
            id,
            url,
            others,
            sharing,
        } = overlap;
        let claimer = (id, sharing.carried_prs());
        let parties = match self.overlap_parties(daemon, claimer, others).await {
            Ok(parties) => parties,
            Err(error) => {
                log!("cannot tell the spaces that share {url}: {error:#}");
                return;
            }
        };
        let (claimer, others) = parties;
        for other in &others {
            tell_pair(daemon, url, &claimer, other, sharing.cause()).await;
        }
    }

    /// The claiming space `id`, with the PRs it `carried`, and `others`,
    /// each with its route.
    async fn overlap_parties(
        &self,
        daemon: &dyn Daemon,
        (id, carried): (&SpaceId, &[ItemRef]),
        others: &[Worker],
    ) -> Result<(Party, Vec<Party>)> {
        let id = id.to_owned();
        let mut claimer = (self.store)
            .read(move |read| super::workers::space_worker(read, &id))
            .await?;
        for pr in carried {
            if !claimer.prs.contains(pr) {
                claimer.prs.push(pr.clone());
            }
        }
        let claimer = party(daemon, claimer).await?;
        let mut parties = Vec::new();
        for other in others {
            parties.push(party(daemon, other.clone()).await?);
        }
        Ok((claimer, parties))
    }
}

/// Tell `claimer`, which `cause` says how it took on `url`, and `other`,
/// which works it too, each through its own agent and its coordinator, and
/// a coordinator they share once.
async fn tell_pair(
    daemon: &dyn Daemon,
    url: &ItemRef,
    claimer: &Party,
    other: &Party,
    cause: &str,
) {
    let kind = AlertKind::IssueShared;
    let (me, them) = (&claimer.worker, &other.worker);
    let mine = format!("{them} also works {url}; this space {cause}.");
    daemon.alerts().tell_space(&me.id, kind, mine).await;
    let theirs = format!("{me} now also works {url}; it {cause}.");
    daemon.alerts().tell_space(&them.id, kind, theirs).await;
    let pair = format!("{me} and {them} both work {url}; {me} {cause}.");
    daemon
        .alerts()
        .notify_about(about(me), kind, pair.clone())
        .await;
    if claimer.route != other.route {
        daemon.alerts().notify_about(about(them), kind, pair).await;
    }
}

fn about(worker: &Worker) -> About {
    About {
        name: Some(worker.name.clone()),
        id: Some(worker.id.clone()),
        subject: None,
    }
}

async fn party(daemon: &dyn Daemon, worker: Worker) -> Result<Party> {
    let route = daemon.routing().coordinator_route(&worker.id).await?;
    Ok(Party { worker, route })
}
