use std::cmp::Reverse;

use shoal_protocol::entities::Page;
use shoal_selectors::Selector;

use super::graph::Candidate;

/// The order of members: by kind, then by owner, then newest first, which
/// for numbers that only grow is the highest first. The whole selector
/// orders members whose owners share a number, such as `s3/t2/post1` and
/// `s4/t2/post1`, so each has a place a page can start after.
fn order(selector: &Selector) -> (usize, Option<u64>, Reverse<u64>, Selector) {
    let kind = selector.kind();
    let rank = (shoal_selectors::Kind::ALL.iter())
        .position(|other| *other == kind)
        .unwrap_or_default();
    (
        rank,
        selector.owner_number(),
        Reverse(selector.number()),
        *selector,
    )
}

pub(crate) fn paged(
    found: Vec<Candidate>,
    page: &Page,
) -> (Vec<Candidate>, usize, Option<Selector>) {
    let mut found = found;
    found.sort_by_key(|candidate| order(&candidate.selector));
    found.dedup_by(|later, earlier| later.selector == earlier.selector);
    // A thread several spaces number is one member, under its first
    // selector, and so is each of its posts.
    let mut shared = std::collections::HashSet::new();
    found.retain(|candidate| candidate.shared.is_none_or(|one| shared.insert(one)));
    let total = found.len();
    let start = match &page.after {
        Some(after) => {
            let after = order(after);
            (found.iter())
                .position(|candidate| order(&candidate.selector) > after)
                .unwrap_or(total)
        }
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
