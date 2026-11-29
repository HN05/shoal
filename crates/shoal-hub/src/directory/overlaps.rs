//! The spaces on different machines that work one issue, which the hub finds
//! as reports arrive. Each machine finds those among its own spaces itself.
//! See `docs/design/hub.md`.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::{Connection, params};
use shoal_daemon_base::notifications::About;
use shoal_ids::{member_ids::MemberId, space_ids::SpaceId};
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

/// How long a pair's delivery may take before a later report tries it
/// again, as after a failed one or a hub that stopped meanwhile.
const RETRY_AFTER: std::time::Duration = std::time::Duration::from_secs(60);

/// Two spaces of different machines that work `url`, which the hub has yet
/// to tell of it: `reported`, of the report that made the overlap, and
/// `other`.
#[derive(Debug, Clone)]
pub(crate) struct Overlap {
    pub(crate) url: String,
    pub(crate) reported: Party,
    pub(crate) other: Party,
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
            if self.tell_pair(daemon, &own, &overlap, &machines).await {
                (self.store)
                    .write(move |tx| record_told(tx, &overlap))
                    .await?;
            }
        }
        Ok(())
    }

    /// Tell both spaces of `overlap` and whoever coordinates them; whether
    /// every delivery went or waits at the hub.
    async fn tell_pair(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
        overlap: &Overlap,
        machines: &[Member],
    ) -> bool {
        let (reported, other) = (&overlap.reported, &overlap.other);
        let (mine, theirs) = (
            worker(&reported.listed, machines),
            worker(&other.listed, machines),
        );
        let url = &overlap.url;
        let told = [
            told_space(
                &reported.listed,
                format!("{theirs} also works {url}; the hub found both."),
            ),
            told_space(
                &other.listed,
                format!("{mine} also works {url}; the hub found both."),
            ),
        ];
        let mut delivered = true;
        for told in told {
            delivered &= self.tell_overlap(daemon, own, told).await;
        }
        let pair = format!("{mine} and {theirs} both work {url}; the hub found both.");
        delivered &= self
            .tell_coordinator(daemon, own, reported, pair.clone())
            .await;
        if reported.coordinator != other.coordinator {
            delivered &= self.tell_coordinator(daemon, own, other, pair).await;
        }
        delivered
    }

    /// Tell whoever coordinates `party` `message`: the agent of its
    /// coordinator, or else the user; whether it went.
    async fn tell_coordinator(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
        party: &Party,
        message: String,
    ) -> bool {
        let space = &party.listed.space;
        let Some(coordinator) = &party.coordinator else {
            let about = About::space(&space.name, &space.id);
            self.notify(daemon, about, AlertKind::IssueShared, message)
                .await;
            return true;
        };
        let told = Told {
            above: coordinator.clone(),
            about: Some(ToldAbout {
                space: space.id.clone(),
                name: space.name.clone(),
            }),
            for_user: true,
            exact: false,
            record: alert(message),
        };
        self.tell_overlap(daemon, own, told).await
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

/// What tells the agent of `listed` `message`, which waits for that agent
/// to start.
fn told_space(listed: &Listed, message: String) -> Told {
    Told {
        above: listed.space.id.clone(),
        about: None,
        for_user: false,
        exact: true,
        record: alert(message),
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
        prs: space.prs.clone(),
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
        for url in &space.space.issues {
            for other in listed {
                if let Some(overlap) = tree.overlap(url.url(), space, other)
                    && reserve_new(tx, &overlap, now)?
                {
                    overlaps.push(overlap);
                }
            }
        }
    }
    for (url, first, second) in stale_pending(tx, now - RETRY_AFTER)? {
        let find = |id: &SpaceId| listed.iter().find(|listed| &listed.space.id == id);
        let overlap = match (find(&first), find(&second)) {
            (Some(a), Some(b)) => tree.overlap(&url, a, b),
            _ => None,
        };
        match overlap {
            Some(overlap) => {
                retry(tx, &overlap, now)?;
                overlaps.push(overlap);
            }
            None => forget(tx, &url, &first, &second)?,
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

    /// The overlap `a` and `b` make on `url`: both work it, on different
    /// machines, and neither is above the other.
    fn overlap(&self, url: &str, a: &Listed, b: &Listed) -> Option<Overlap> {
        let works = |listed: &Listed| (listed.space.issues.iter()).any(|issue| issue.url() == url);
        let apart = a.machine != b.machine && !self.on_one_line(&a.space.id, &b.space.id);
        (apart && works(a) && works(b)).then(|| Overlap {
            url: url.to_owned(),
            reported: self.party(a),
            other: self.party(b),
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

/// Reserve the pair of `overlap` for its delivery beginning `now`,
/// returning whether the hub had not known it.
fn reserve_new(tx: &Write<'_>, overlap: &Overlap, now: UnixTime) -> Result<bool> {
    let (first, second) = pair(overlap);
    let added = tx.execute(
        "INSERT OR IGNORE INTO hub_issue_overlaps(url,first_id,second_id,attempted_at)
            VALUES (?1,?2,?3,?4)",
        params![overlap.url, first, second, now],
    )?;
    Ok(added > 0)
}

/// The pending pairs whose delivery began before `before`.
fn stale_pending(db: &Connection, before: UnixTime) -> Result<Vec<(String, SpaceId, SpaceId)>> {
    Ok(db
        .prepare(
            "SELECT url,first_id,second_id FROM hub_issue_overlaps
                WHERE told=0 AND attempted_at<?1",
        )?
        .query_map([before], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?
        .collect::<rusqlite::Result<_>>()?)
}

/// Begin the delivery of `overlap`'s pending pair again `now`.
fn retry(tx: &Write<'_>, overlap: &Overlap, now: UnixTime) -> Result<()> {
    let (first, second) = pair(overlap);
    tx.execute(
        "UPDATE hub_issue_overlaps SET attempted_at=?4
            WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![overlap.url, first, second, now],
    )?;
    Ok(())
}

fn forget(tx: &Write<'_>, url: &str, first: &SpaceId, second: &SpaceId) -> Result<()> {
    tx.execute(
        "DELETE FROM hub_issue_overlaps WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![url, first, second],
    )?;
    Ok(())
}

/// Record that the pair of `overlap` heard of it.
fn record_told(tx: &Write<'_>, overlap: &Overlap) -> Result<()> {
    let (first, second) = pair(overlap);
    tx.execute(
        "UPDATE hub_issue_overlaps SET told=1 WHERE url=?1 AND first_id=?2 AND second_id=?3",
        params![overlap.url, first, second],
    )?;
    Ok(())
}

/// The space IDs of `overlap`'s pair, in order.
fn pair(overlap: &Overlap) -> (&SpaceId, &SpaceId) {
    let (a, b) = (
        &overlap.reported.listed.space.id,
        &overlap.other.listed.space.id,
    );
    ordered(a, b)
}

fn ordered<'a>(a: &'a SpaceId, b: &'a SpaceId) -> (&'a SpaceId, &'a SpaceId) {
    if a <= b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests;
