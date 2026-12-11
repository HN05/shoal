//! The spaces of this machine that work an issue, and the claim of an issue
//! that they refuse. See `docs/design/links.md`.
use std::collections::HashSet;

use anyhow::{Context, Result};
use shoal_core::refusal::{Reason, Refusal};
use shoal_forge_types::items::reference::ItemRef;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::links::issue::{Claim, Worker};
use shoal_store::{Read, tree};

use super::details;
use crate::daemon::Records;

/// Who claims an issue, whose ancestor line holds no other worker.
#[derive(Debug, Clone, Copy)]
pub enum Claimant<'a> {
    /// An existing space, whose line runs above and below it.
    Space(&'a SpaceId),
    /// A new space below this parent, or a top-level one, whose line runs
    /// only above it.
    Below(Option<&'a SpaceId>),
}

/// The spaces that link `url` as assigned and are not done, besides those
/// on the ancestor line of `claimant` and those of `beyond`, the line's
/// spaces only the hub's directory shows, by number.
pub fn workers(
    read: &Read,
    records: &dyn Records,
    url: &str,
    claimant: Claimant<'_>,
    beyond: &HashSet<SpaceId>,
) -> Result<Vec<Worker>> {
    let mut line = ancestor_line(read, claimant)?;
    line.extend(beyond.iter().cloned());
    let mut workers = Vec::new();
    for worker in assigned_to(read, records, url)? {
        if !line.contains(&worker.id) {
            let prs = crate::pr::watched_prs(read.state(), &worker.id);
            workers.push(Worker { prs, ..worker });
        }
    }
    Ok(workers)
}

/// Refuse a `claim` of `url` by `claimant` that other spaces of this
/// machine work, besides those of `beyond`, unless it is shared; returns
/// the workers it shares the issue with.
pub fn check_claim(
    read: &Read,
    records: &dyn Records,
    url: &ItemRef,
    (claimant, beyond): (Claimant<'_>, &HashSet<SpaceId>),
    claim: Claim,
) -> Result<Vec<Worker>> {
    let workers = workers(read, records, url.url(), claimant, beyond)?;
    if claim.is_sole() && !workers.is_empty() {
        return Err(refusal(url, &workers).into());
    }
    Ok(workers)
}

/// The refusal of a claim of `url` that `workers` work.
pub(super) fn refusal(url: &ItemRef, workers: &[Worker]) -> Refusal {
    let names: Vec<_> = workers.iter().map(Worker::to_string).collect();
    let message = format!("{url} is already worked by {}", names.join(", "));
    Refusal::new(Reason::IssueWorked, message)
}

/// The spaces of `claimant`'s line: an existing space, those above it and
/// those below it; for a new space, its parent and those above.
fn ancestor_line(read: &Read, claimant: Claimant<'_>) -> Result<HashSet<SpaceId>> {
    let (top, below) = match claimant {
        Claimant::Space(id) => (Some(id), true),
        Claimant::Below(parent) => (parent, false),
    };
    let Some(top) = top else {
        return Ok(HashSet::new());
    };
    let mut line: HashSet<SpaceId> = tree::above(read.state(), top).into_iter().collect();
    line.insert(top.clone());
    if below {
        line.extend(tree::subtree(read.state(), top));
    }
    Ok(line)
}

/// The space `id` as the workers of an issue name it, with its PRs.
pub fn space_worker(read: &Read, id: &SpaceId) -> Result<Worker> {
    let worker = unlinked_worker(read, id)?.with_context(|| format!("no space {id}"))?;
    let prs = crate::pr::watched_prs(read.state(), id);
    Ok(Worker { prs, ..worker })
}

/// The spaces that link `url` as assigned and are not done, without their
/// PRs, by number.
fn assigned_to(read: &Read, records: &dyn Records, url: &str) -> Result<Vec<Worker>> {
    let mut workers = Vec::new();
    for linked in details::of_issue(read.state(), url) {
        if records.spaces().space_done(read.state(), &linked.key) {
            continue;
        }
        workers.extend(unlinked_worker(read, &linked.key)?);
    }
    workers.sort_by(|a, b| (a.number, &a.id).cmp(&(b.number, &b.id)));
    Ok(workers)
}

/// A worker of this machine from its space's ID, number and name, before
/// its PRs are read.
/// The space `id` as a worker, without its PRs, while it exists.
fn unlinked_worker(read: &Read, id: &SpaceId) -> Result<Option<Worker>> {
    Ok(
        shoal_store::spaces::named(read.state(), id).map(|named| Worker {
            id: id.clone(),
            number: named.number,
            name: named.name,
            machine: None,
            prs: Vec::new(),
        }),
    )
}

#[cfg(test)]
mod tests;
