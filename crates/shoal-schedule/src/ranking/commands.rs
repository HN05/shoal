//! The commands that waits for commands name. Each ranks with the space it
//! serves, and at least as high as all work waiting for it, through any chain
//! of waits; its space keeps its own rank.
use std::collections::{HashMap, HashSet};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{
    priority::Priority,
    rank::{Band, Dependency, Tier},
};

use super::{Standing, own, place, seeds};
use crate::snapshot::{Carries, CommandRef, CommandWait, Edge, Entry, Node, Snapshot, Work};

/// Give each command a wait names a rank of its own to raise, once `standing`
/// has the spaces' ranks: a waiting entry the rank it has by itself, and any
/// other its space's. One without a space has the default.
pub(super) fn seed(standing: &mut Standing, snapshot: &Snapshot, waits: &[CommandWait]) {
    for command in refs(waits) {
        let waiting = (snapshot.entries.iter()).find(|entry| entry.id == command.id);
        let served = (command.space.clone()).and_then(|id| standing.get(&Node::Space(id)));
        let rank = match (waiting, served) {
            (Some(entry), _) => place(entry, standing, snapshot).rank,
            // Its edge from the space gives it the rank.
            (None, Some(_)) => continue,
            (None, None) => own(Priority::default(), Tier::New),
        };
        standing
            .entry(Node::Entry(command.id.clone()))
            .or_insert(rank);
    }
}

/// The waits for commands, with each wait of a warming in the queue made one
/// of the work that needs its outputs, whose rank it runs at. A speculative
/// warming so lends its holder nothing.
pub(super) fn waits(snapshot: &Snapshot) -> Vec<CommandWait> {
    let entry = |id| snapshot.entries.iter().find(|entry| entry.id == id);
    (snapshot.command_waits.iter())
        .flat_map(|wait| match entry(wait.waiter.id.clone()) {
            Some(warming) if warms(warming) => (consumers(warming, snapshot).into_iter())
                .map(|consumer| CommandWait {
                    waiter: reference(consumer),
                    ..wait.clone()
                })
                .collect(),
            _ => vec![wait.clone()],
        })
        .collect()
}

fn warms(entry: &Entry) -> bool {
    matches!(entry.work, Work::SeedBuild { .. })
}

/// The waiting work that needs the outputs of `warming`, directly or through
/// other warmings.
fn consumers<'a>(warming: &'a Entry, snapshot: &'a Snapshot) -> Vec<&'a Entry> {
    let mut seen = HashSet::from([&warming.id]);
    let mut warmings = vec![warming];
    let mut consumers = Vec::new();
    while let Some(warming) = warmings.pop() {
        for entry in &snapshot.entries {
            if !seeds::awaits(entry, warming, snapshot) || !seen.insert(&entry.id) {
                continue;
            }
            match warms(entry) {
                true => warmings.push(entry),
                false => consumers.push(entry),
            }
        }
    }
    consumers
}

/// Its rank already counts the spaces it serves.
fn reference(entry: &Entry) -> CommandRef {
    CommandRef {
        id: entry.id.clone(),
        space: None,
        label: entry.name.clone(),
    }
}

/// The edges by which each command takes its space's rank, and each holder
/// its waiters'.
pub(super) fn edges(waits: &[CommandWait]) -> Vec<Edge> {
    let served = refs(waits).filter_map(|command| {
        Some(Edge {
            waiting: Node::Space(command.space.clone()?),
            on: Node::Entry(command.id.clone()),
            dependency: Dependency::Serves,
            carries: Carries::Rank,
        })
    });
    let waiting = waits.iter().map(|wait| Edge {
        waiting: Node::Entry(wait.waiter.id.clone()),
        on: Node::Entry(wait.holder.id.clone()),
        dependency: wait.dependency,
        carries: Carries::Rank,
    });
    served.chain(waiting).collect()
}

/// The band each command a wait names ranks in.
pub(super) fn bands(standing: &Standing, snapshot: &Snapshot) -> HashMap<QueueEntryId, Band> {
    refs(&snapshot.command_waits)
        .filter_map(|command| {
            let rank = standing.get(&Node::Entry(command.id.clone()))?;
            Some((command.id.clone(), rank.band()))
        })
        .collect()
}

pub(super) fn label(id: &QueueEntryId, snapshot: &Snapshot) -> Option<String> {
    refs(&snapshot.command_waits)
        .find(|command| command.id == *id)
        .map(|command| command.label.clone())
}

fn refs(waits: &[CommandWait]) -> impl Iterator<Item = &CommandRef> {
    waits.iter().flat_map(|wait| [&wait.waiter, &wait.holder])
}
