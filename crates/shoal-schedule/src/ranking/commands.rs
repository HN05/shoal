//! The admitted commands that waits between commands name. Each ranks with
//! the space it serves, and at least as high as every command waiting for
//! it, through any chain of waits; its space keeps its own rank.
use std::collections::HashMap;

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::{
    priority::Priority,
    rank::{Band, Dependency, Tier},
};

use super::{Standing, own};
use crate::snapshot::{Carries, CommandRef, Edge, Node, Snapshot};

/// Give each command a wait names a rank of its own to raise.
pub(super) fn seed(standing: &mut Standing, snapshot: &Snapshot) {
    for command in refs(snapshot) {
        (standing.entry(Node::Entry(command.id.clone())))
            .or_insert_with(|| own(Priority::default(), Tier::New));
    }
}

/// The edges by which each command takes its space's rank, and each holder
/// its waiters'.
pub(super) fn edges(snapshot: &Snapshot) -> Vec<Edge> {
    let served = refs(snapshot).filter_map(|command| {
        Some(Edge {
            waiting: Node::Space(command.space.clone()?),
            on: Node::Entry(command.id.clone()),
            dependency: Dependency::Serves,
            carries: Carries::Rank,
        })
    });
    let waits = (snapshot.command_waits.iter()).map(|wait| Edge {
        waiting: Node::Entry(wait.waiter.id.clone()),
        on: Node::Entry(wait.holder.id.clone()),
        dependency: wait.dependency,
        carries: Carries::Rank,
    });
    served.chain(waits).collect()
}

/// The band each command a wait names ranks in.
pub(super) fn bands(standing: &Standing, snapshot: &Snapshot) -> HashMap<QueueEntryId, Band> {
    refs(snapshot)
        .filter_map(|command| {
            let rank = standing.get(&Node::Entry(command.id.clone()))?;
            Some((command.id.clone(), rank.band()))
        })
        .collect()
}

pub(super) fn label(id: &QueueEntryId, snapshot: &Snapshot) -> Option<String> {
    refs(snapshot)
        .find(|command| command.id == *id)
        .map(|command| command.label.clone())
}

fn refs(snapshot: &Snapshot) -> impl Iterator<Item = &CommandRef> {
    (snapshot.command_waits.iter()).flat_map(|wait| [&wait.waiter, &wait.holder])
}
