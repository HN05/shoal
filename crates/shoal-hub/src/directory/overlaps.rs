//! The spaces on different machines that work one issue, which the hub finds
//! as reports arrive. Each machine finds those among its own spaces itself.
//! See `docs/design/hub.md`.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use shoal_daemon_base::notifications::About;
use shoal_ids::{delivery_ids::DeliveryId, member_ids::MemberId, space_ids::SpaceId};
use shoal_protocol::{
    alerts::AlertKind,
    hub::{
        Member,
        directory::Listed,
        routing::{Told, ToldAbout, ToldRecord},
    },
    links::issue::Worker,
};
use shoal_store::Write;

use crate::{Hub, daemon::Daemon, log, time::UnixTime};
use records::{
    claim, delivered, forget, record_delivered, record_told, reserve_new, retry, stale_pending,
};

/// How long a pair's delivery may take before a later report tries it
/// again, as after a failed one or a hub that stopped meanwhile: past the
/// longest a delivery can take, each of its recipients' calls waiting its
/// full time, so a retry never overlaps one still running.
const RETRY_AFTER: std::time::Duration = crate::session::CALL_TIMEOUT
    .saturating_mul(RECIPIENTS)
    .saturating_add(std::time::Duration::from_secs(60));

/// The most recipients a pair's alerts have: its two spaces and a
/// coordinator, or the user, for each.
const RECIPIENTS: u32 = 4;

/// Two spaces of different machines that work `url`, which the hub has yet
/// to tell of it: `reported`, of the report that made the overlap, and
/// `other`.
#[derive(Debug, Clone)]
pub(crate) struct Overlap {
    pub(crate) url: String,
    pub(crate) reported: Party,
    pub(crate) other: Party,
    /// The attempt its report reserved it as, which its delivery claims
    /// it from.
    pub(crate) attempt: i64,
    /// When the hub found the pair, which every attempt's deliveries name.
    pub(crate) found_at: UnixTime,
}

/// A space of an [`Overlap`] with the space whose agent coordinates it,
/// none for the user.
#[derive(Debug, Clone)]
pub(crate) struct Party {
    pub(crate) listed: Listed,
    pub(crate) coordinator: Option<SpaceId>,
}

impl Hub {
    /// Tell both spaces of each of `overlaps`, and whoever coordinates them,
    /// or else the user, once where they share one, and record each pair
    /// whose alerts all went as told. Another stays pending, which a later
    /// report tries again.
    pub(super) async fn alert_overlaps(
        &self,
        daemon: &dyn Daemon,
        overlaps: Vec<Overlap>,
    ) -> Result<()> {
        if overlaps.is_empty() {
            return Ok(());
        }
        let machines = self.local_hub_overview(daemon).await?.members;
        let own = self.own_member().await?;
        for overlap in overlaps {
            // A delivery claims its pair as it begins, so a retry waits out
            // this delivery rather than the batch's, and one that started
            // meanwhile keeps the pair.
            let (key, begun) = (overlap.clone(), UnixTime::now());
            if !(self.store)
                .write(move |tx| Ok(claim(tx, &key, begun)))
                .await?
            {
                continue;
            }
            let pending = deliveries(&overlap, &machines);
            let delivered = delivered(&self.store.state(), &overlap);
            let mut all = true;
            for delivery in pending {
                if delivered.contains(&delivery.recipient) {
                    continue;
                }
                let went = self.deliver(daemon, &own, delivery.told).await;
                if went {
                    let (overlap, recipient) = (overlap.clone(), delivery.recipient);
                    (self.store)
                        .write(move |tx| {
                            record_delivered(tx, &overlap, &recipient);
                            Ok(())
                        })
                        .await?;
                }
                all &= went;
            }
            if all {
                (self.store)
                    .write(move |tx| {
                        record_told(tx, &overlap);
                        Ok(())
                    })
                    .await?;
            }
        }
        Ok(())
    }

    /// Hand `told` on: to the user, or routed from the hub's own machine,
    /// which holds it for a machine that is offline; whether it went or
    /// waits.
    async fn deliver(&self, daemon: &dyn Daemon, own: &MemberId, told: Telling) -> bool {
        match told {
            Telling::User { about, message } => {
                (self.notify(daemon, about, AlertKind::IssueShared, message)).await;
                true
            }
            Telling::Routed(told) => self.tell_overlap(daemon, own, told).await,
        }
    }

    /// Route `told` from the hub's own machine, which holds it for a machine
    /// that is offline; whether it went or waits. A failure is logged.
    async fn tell_overlap(&self, daemon: &dyn Daemon, own: &MemberId, told: Told) -> bool {
        let above = told.above.clone();
        match self.route_told(daemon, own, told).await {
            Ok(_) => true,
            Err(error) => {
                log!("cannot tell space {above} of the issue it shares: {error:#}");
                false
            }
        }
    }
}

/// One alert of an [`Overlap`], with the recipient its delivery records.
/// A routed one keeps its delivery's ID across attempts, so a machine that
/// queued it before queues it no second time.
struct Delivery {
    recipient: String,
    told: Telling,
}

/// How an alert reaches its recipient.
enum Telling {
    User { about: About, message: String },
    Routed(Told),
}

/// The alerts of `overlap`: each space's own, and the pair's for whoever
/// coordinates each, once where they share one, naming machines by
/// `machines`.
fn deliveries(overlap: &Overlap, machines: &[Member]) -> Vec<Delivery> {
    let (reported, other) = (&overlap.reported, &overlap.other);
    let (mine, theirs) = (
        worker(&reported.listed, machines),
        worker(&other.listed, machines),
    );
    let url = &overlap.url;
    let space = |party: &Party, message: String| {
        let recipient = format!("space {}", party.listed.space.id);
        let delivery = delivery_id(overlap, &recipient);
        Delivery {
            recipient,
            told: Telling::Routed(told_space(&party.listed, message, delivery)),
        }
    };
    let pair = format!("{mine} and {theirs} both work {url}; the hub found both.");
    let mut deliveries = vec![
        space(
            reported,
            format!("{theirs} also works {url}; the hub found both."),
        ),
        space(
            other,
            format!("{mine} also works {url}; the hub found both."),
        ),
        coordinator(overlap, reported, pair.clone()),
    ];
    if reported.coordinator != other.coordinator {
        deliveries.push(coordinator(overlap, other, pair));
    }
    deliveries
}

/// The ID of the delivery of `overlap`'s alert to `recipient`, the same
/// for each attempt.
fn delivery_id(overlap: &Overlap, recipient: &str) -> DeliveryId {
    let (first, second) = ordered(
        &overlap.reported.listed.space.id,
        &overlap.other.listed.space.id,
    );
    let (url, found) = (&overlap.url, overlap.found_at.seconds());
    DeliveryId::from(format!(
        "issue overlap {url} {first} {second} {found}: {recipient}"
    ))
}

/// The pair's alert `message` for whoever coordinates `party` of
/// `overlap`: the agent of its coordinator, or else the user.
fn coordinator(overlap: &Overlap, party: &Party, message: String) -> Delivery {
    let space = &party.listed.space;
    let Some(coordinator) = &party.coordinator else {
        let about = About::space(&space.name, &space.id);
        return Delivery {
            recipient: "user".to_owned(),
            told: Telling::User { about, message },
        };
    };
    let recipient = format!("coordinator {coordinator}");
    let told = Told {
        above: coordinator.clone(),
        about: Some(ToldAbout {
            space: space.id.clone(),
            name: space.name.clone(),
        }),
        for_user: true,
        exact: false,
        record: alert(message),
        delivery: delivery_id(overlap, &recipient),
    };
    Delivery {
        recipient,
        told: Telling::Routed(told),
    }
}

/// What tells the agent of `listed` `message` by `delivery`, which waits
/// for that agent to start.
fn told_space(listed: &Listed, message: String, delivery: DeliveryId) -> Told {
    Told {
        above: listed.space.id.clone(),
        about: None,
        for_user: false,
        exact: true,
        record: alert(message),
        delivery,
    }
}

fn alert(message: String) -> ToldRecord {
    ToldRecord::Alert {
        kind: AlertKind::IssueShared,
        message,
        files: Vec::new(),
    }
}

/// `listed` as the alerts name it, with its machine's name in `machines`.
fn worker(listed: &Listed, machines: &[Member]) -> Worker {
    let space = &listed.space;
    let machine = (machines.iter())
        .find(|machine| machine.id == listed.machine)
        .map_or_else(
            || listed.machine.to_string(),
            |machine| machine.name.clone(),
        );
    Worker {
        id: space.id.clone(),
        number: Some(space.number),
        name: space.name.clone(),
        machine: Some(machine),
        prs: space.assigned_prs().cloned().collect(),
    }
}

/// The overlaps to tell at `now`: each the `reported` spaces newly make
/// with a space of another machine in `listed`, the directory's spaces,
/// besides those on its ancestor line, and each pending one whose delivery
/// began [`RETRY_AFTER`] ago. Reserves each, so another report tells it
/// only once that time passed, and forgets a pending pair that works the
/// issue no more.
pub(super) fn due_overlaps(
    tx: &Write<'_>,
    listed: &[Listed],
    reported: &HashSet<SpaceId>,
    now: UnixTime,
) -> Result<Vec<Overlap>> {
    let tree = Tree::of(listed);
    let mut overlaps = Vec::new();
    for space in listed
        .iter()
        .filter(|listed| reported.contains(&listed.space.id))
    {
        for url in space.space.worked_issues() {
            for other in listed {
                if let Some(overlap) = tree.overlap(url.url(), space, other, now)
                    && reserve_new(tx, &overlap)
                {
                    overlaps.push(overlap);
                }
            }
        }
    }
    for (url, first, second) in stale_pending(&tx.state(), now - RETRY_AFTER) {
        let find = |id: &SpaceId| listed.iter().find(|listed| &listed.space.id == id);
        let overlap = match (find(&first), find(&second)) {
            (Some(a), Some(b)) => tree.overlap(&url, a, b, now),
            _ => None,
        };
        match overlap {
            Some(mut overlap) => {
                (overlap.attempt, overlap.found_at) = retry(tx, &overlap, now)?;
                overlaps.push(overlap);
            }
            None => forget(tx, &url, &first, &second),
        }
    }
    Ok(overlaps)
}

/// The directory's spaces by the space above each, and those with an
/// agent.
struct Tree<'a> {
    parents: HashMap<&'a SpaceId, &'a SpaceId>,
    agents: HashSet<&'a SpaceId>,
}

impl<'a> Tree<'a> {
    fn of(listed: &'a [Listed]) -> Self {
        let parents = (listed.iter())
            .filter_map(|listed| Some((&listed.space.id, listed.space.parent.as_ref()?)))
            .collect();
        let agents = (listed.iter())
            .filter(|listed| listed.space.agent)
            .map(|listed| &listed.space.id)
            .collect();
        Self { parents, agents }
    }

    /// The overlap `a` and `b` make on `url`, as the hub finds it
    /// `found_at`: both work it, on different machines, and neither is
    /// above the other.
    fn overlap(&self, url: &str, a: &Listed, b: &Listed, found_at: UnixTime) -> Option<Overlap> {
        let works =
            |listed: &Listed| (listed.space.worked_issues()).any(|issue| issue.url() == url);
        let apart = a.machine != b.machine && !self.on_one_line(&a.space.id, &b.space.id);
        (apart && works(a) && works(b)).then(|| Overlap {
            url: url.to_owned(),
            reported: self.party(a),
            other: self.party(b),
            attempt: 0,
            found_at,
        })
    }

    /// `listed` with the nearest space above it with an agent.
    fn party(&self, listed: &Listed) -> Party {
        let coordinator = (self.above(&listed.space.id).into_iter())
            .find(|id| self.agents.contains(id))
            .cloned();
        Party {
            listed: listed.clone(),
            coordinator,
        }
    }

    /// Whether `a` is above `b`, or `b` above `a`.
    fn on_one_line(&self, a: &SpaceId, b: &SpaceId) -> bool {
        self.above(a).contains(&b) || self.above(b).contains(&a)
    }

    /// The spaces above `id`, nearest first.
    fn above(&self, id: &SpaceId) -> Vec<&'a SpaceId> {
        let mut above: Vec<&SpaceId> = Vec::new();
        let mut next = self.parents.get(id).copied();
        while let Some(parent) = next {
            if above.contains(&parent) {
                break;
            }
            above.push(parent);
            next = self.parents.get(parent).copied();
        }
        above
    }
}

fn ordered<'a>(a: &'a SpaceId, b: &'a SpaceId) -> (&'a SpaceId, &'a SpaceId) {
    if a <= b { (a, b) } else { (b, a) }
}

pub(crate) mod records;
#[cfg(test)]
mod tests;
