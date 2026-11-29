//! The spaces on different machines that work one issue, which the hub finds
//! as reports arrive. Each machine finds those among its own spaces itself.
//! See `docs/design/hub.md`.
use std::collections::{HashMap, HashSet};

use anyhow::Result;
use rusqlite::params;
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
    pub(crate) reported: Listed,
    pub(crate) other: Listed,
}

impl Hub {
    /// Tell both spaces of each of `overlaps`, through their own agents,
    /// and whoever coordinates them, or else the user, once where they
    /// share one.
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
            let (reported, other) = (&overlap.reported, &overlap.other);
            let (mine, theirs) = (worker(reported, &machines), worker(other, &machines));
            let url = &overlap.url;
            let told = format!("{theirs} also works {url}; the hub found both.");
            self.tell_overlap(daemon, &own, told_space(reported, told))
                .await;
            let told = format!("{mine} also works {url}; the hub found both.");
            self.tell_overlap(daemon, &own, told_space(other, told))
                .await;
            let pair = format!("{mine} and {theirs} both work {url}; the hub found both.");
            self.tell_coordinator(daemon, &own, reported, pair.clone())
                .await;
            if reported.space.parent != other.space.parent {
                self.tell_coordinator(daemon, &own, other, pair).await;
            }
        }
        Ok(())
    }

    /// Tell whoever coordinates `listed` `message`: the agent of the
    /// nearest space above it with one, or else the user.
    async fn tell_coordinator(
        &self,
        daemon: &dyn Daemon,
        own: &MemberId,
        listed: &Listed,
        message: String,
    ) {
        let space = &listed.space;
        let Some(parent) = &space.parent else {
            let about = About::space(&space.name, &space.id);
            self.notify(daemon, about, AlertKind::IssueShared, message)
                .await;
            return;
        };
        let told = Told {
            above: parent.clone(),
            about: Some(ToldAbout {
                space: space.id.clone(),
                name: space.name.clone(),
            }),
            for_user: true,
            record: alert(message),
        };
        self.tell_overlap(daemon, own, told).await;
    }

    /// Route `told` from the hub's own machine; a failure is logged.
    async fn tell_overlap(&self, daemon: &dyn Daemon, own: &MemberId, told: Told) {
        let above = told.above.clone();
        if let Err(error) = self.route_told(daemon, own, told).await {
            log!("cannot tell space {above} of the issue it shares: {error:#}");
        }
    }
}

/// What tells the agent of `listed` `message`.
fn told_space(listed: &Listed, message: String) -> Told {
    Told {
        above: listed.space.id.clone(),
        about: None,
        for_user: false,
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
/// ancestor line, recorded as told so each pair hears once per issue.
pub(super) fn record_new(
    tx: &Write<'_>,
    listed: &[Listed],
    reported: &HashSet<SpaceId>,
) -> Result<Vec<Overlap>> {
    let parents: HashMap<&SpaceId, &SpaceId> = (listed.iter())
        .filter_map(|listed| Some((&listed.space.id, listed.space.parent.as_ref()?)))
        .collect();
    let mut overlaps = Vec::new();
    for space in listed
        .iter()
        .filter(|listed| reported.contains(&listed.space.id))
    {
        for url in &space.space.issues {
            for other in listed {
                if other.machine == space.machine
                    || !other.space.issues.contains(url)
                    || on_one_line(&parents, &space.space.id, &other.space.id)
                {
                    continue;
                }
                if record_told(tx, url.url(), &space.space.id, &other.space.id)? {
                    overlaps.push(Overlap {
                        url: url.url().to_owned(),
                        reported: space.clone(),
                        other: other.clone(),
                    });
                }
            }
        }
    }
    Ok(overlaps)
}

/// Whether `a` is above `b`, or `b` above `a`, by `parents`.
fn on_one_line(parents: &HashMap<&SpaceId, &SpaceId>, a: &SpaceId, b: &SpaceId) -> bool {
    above(parents, a).contains(b) || above(parents, b).contains(a)
}

/// The spaces above `id` by `parents`.
fn above<'a>(parents: &HashMap<&'a SpaceId, &'a SpaceId>, id: &SpaceId) -> HashSet<&'a SpaceId> {
    let mut seen = HashSet::new();
    let mut next = parents.get(id).copied();
    while let Some(parent) = next {
        if !seen.insert(parent) {
            break;
        }
        next = parents.get(parent).copied();
    }
    seen
}

/// Record that the pair `a` and `b` heard of working `url`, returning
/// whether it had not.
fn record_told(tx: &Write<'_>, url: &str, a: &SpaceId, b: &SpaceId) -> Result<bool> {
    let (first, second) = if a <= b { (a, b) } else { (b, a) };
    let added = tx.execute(
        "INSERT OR IGNORE INTO hub_issue_overlaps(url,first_id,second_id) VALUES (?1,?2,?3)",
        params![url, first, second],
    )?;
    Ok(added > 0)
}

#[cfg(test)]
mod tests;
