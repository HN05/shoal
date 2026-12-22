use std::{cmp::Reverse, collections::HashMap};

use shoal_protocol::entities::Page;
use shoal_selectors::Selector;

use super::graph::Candidate;

/// Where a member stands among the PRs of its owner: the queued ones first,
/// in queue order, then the rest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum QueuePlace {
    Queued(usize),
    Unqueued,
}

type Order = (usize, Option<u64>, QueuePlace, Reverse<u64>, Selector);

/// The order of members: by kind, then by owner, then a PR's place in its
/// merge queue, then newest first, which for numbers that only grow is the
/// highest first. The whole selector orders members whose owners share a
/// number, such as `s3/t2/post1` and `s4/t2/post1`, so each has a place a
/// page can start after.
fn order(selector: &Selector, queue_position: Option<usize>) -> Order {
    let kind = selector.kind();
    let rank = (shoal_selectors::Kind::ALL.iter())
        .position(|other| *other == kind)
        .unwrap_or_default();
    (
        rank,
        selector.owner_number(),
        queue_position.map_or(QueuePlace::Unqueued, QueuePlace::Queued),
        Reverse(selector.number()),
        *selector,
    )
}

fn candidate_order(candidate: &Candidate) -> Order {
    order(&candidate.selector, candidate.queue_position)
}

/// One candidate per selector, the first found, at the place in the merge
/// queue that any finding of it gave, so a PR that one selector found queued
/// and another found plain sorts under one key.
fn each_once(found: Vec<Candidate>) -> Vec<Candidate> {
    let mut once: Vec<Candidate> = Vec::with_capacity(found.len());
    let mut index = HashMap::new();
    for candidate in found {
        match index.get(&candidate.selector) {
            Some(&at) => {
                let kept: &mut Candidate = &mut once[at];
                kept.queue_position = kept.queue_position.or(candidate.queue_position);
            }
            None => {
                index.insert(candidate.selector, once.len());
                once.push(candidate);
            }
        }
    }
    once
}

/// Where a page starts after a member that has since left the set, such as
/// a PR that merged or left its queue. Its place in the queue is gone with
/// it, so a page after a PR whose owner has a queue starts again at the
/// owner's first queued PR, repeating members rather than skipping the rest
/// of the queue. Any other starts where the selector alone places it.
fn resumed(found: &[Candidate], after: &Selector) -> usize {
    let (rank, owner, ..) = order(after, None);
    let queued = found.iter().position(|candidate| {
        let (other_rank, other_owner, place, ..) = candidate_order(candidate);
        (other_rank, other_owner) == (rank, owner) && place != QueuePlace::Unqueued
    });
    queued.unwrap_or_else(|| {
        let after = order(after, None);
        (found.iter())
            .position(|candidate| candidate_order(candidate) > after)
            .unwrap_or(found.len())
    })
}

pub(crate) fn paged(
    found: Vec<Candidate>,
    page: &Page,
) -> (Vec<Candidate>, usize, Option<Selector>) {
    let mut found = each_once(found);
    found.sort_by_key(candidate_order);
    // A thread several spaces number is one member, under its first
    // selector, and so is each of its posts.
    let mut shared = std::collections::HashSet::new();
    found.retain(|candidate| candidate.shared.is_none_or(|one| shared.insert(one)));
    let total = found.len();
    let start = match &page.after {
        Some(after) => match found
            .iter()
            .position(|candidate| candidate.selector == *after)
        {
            Some(index) => index + 1,
            None => resumed(&found, after),
        },
        None => 0,
    };
    let limit = page.limit.map_or(total, |limit| limit as usize);
    let shown: Vec<Candidate> = found.into_iter().skip(start).take(limit).collect();
    let next = match start + shown.len() < total {
        true => shown.last().map(|candidate| candidate.selector),
        false => None,
    };
    (shown, total, next)
}

#[cfg(test)]
mod tests;
