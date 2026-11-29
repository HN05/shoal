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

use crate::{Hub, daemon::Daemon, log};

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
    /// or else the user, once where they share one; records each pair told
    /// so it hears once per issue. A pair a delivery failed for is told
    /// again with its machine's next report.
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

/// The overlaps each of the `reported` spaces makes with a space of another
/// machine in `listed`, the directory's spaces, besides those on its
/// ancestor line and pairs told before.
pub(super) fn new_overlaps(
    db: &Connection,
    listed: &[Listed],
    reported: &HashSet<SpaceId>,
) -> Result<Vec<Overlap>> {
    let tree = Tree::of(listed);
    let mut overlaps = Vec::new();
    for space in listed
        .iter()
        .filter(|listed| reported.contains(&listed.space.id))
    {
        for url in &space.space.issues {
            for other in listed {
                if other.machine == space.machine
                    || !other.space.issues.contains(url)
                    || tree.on_one_line(&space.space.id, &other.space.id)
                    || told(db, url.url(), &space.space.id, &other.space.id)?
                {
                    continue;
                }
                overlaps.push(Overlap {
                    url: url.url().to_owned(),
                    reported: tree.party(space),
                    other: tree.party(other),
                });
            }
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

/// Whether the pair `a` and `b` heard of working `url`.
fn told(db: &Connection, url: &str, a: &SpaceId, b: &SpaceId) -> Result<bool> {
    let (first, second) = ordered(a, b);
    let found = db.query_row(
        "SELECT EXISTS(SELECT 1 FROM hub_issue_overlaps
            WHERE url=?1 AND first_id=?2 AND second_id=?3)",
        params![url, first, second],
        |row| row.get(0),
    )?;
    Ok(found)
}

/// Record that the pair of `overlap` heard of it.
fn record_told(tx: &Write<'_>, overlap: &Overlap) -> Result<()> {
    let (a, b) = (
        &overlap.reported.listed.space.id,
        &overlap.other.listed.space.id,
    );
    let (first, second) = ordered(a, b);
    tx.execute(
        "INSERT OR IGNORE INTO hub_issue_overlaps(url,first_id,second_id) VALUES (?1,?2,?3)",
        params![overlap.url, first, second],
    )?;
    Ok(())
}

fn ordered<'a>(a: &'a SpaceId, b: &'a SpaceId) -> (&'a SpaceId, &'a SpaceId) {
    if a <= b { (a, b) } else { (b, a) }
}

#[cfg(test)]
mod tests;
