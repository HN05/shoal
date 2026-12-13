use std::collections::{BTreeMap, BTreeSet};
use std::num::NonZeroU32;

use crate::reviews::Review;
use shoal_protocol::threads::Thread;
use shoal_refs::CommitId;

pub(super) fn question(
    earlier: &[Review],
    head: &CommitId,
    check_after: Option<NonZeroU32>,
) -> Option<String> {
    let first_round = usize::try_from(check_after?.get()).unwrap_or(usize::MAX);
    let round = round(earlier, head);
    let findings: Vec<&Thread> = earlier.iter().flat_map(Review::raised).collect();
    if round < first_round || findings.is_empty() {
        return None;
    }
    let places = match places(&findings).as_slice() {
        [] => String::new(),
        places => format!(
            " Earlier findings name these files most: {}.",
            places.join(", ")
        ),
    };
    Some(format!(
        "This is review round {round} of this work.{places} Decide whether these findings are \
         symptoms of the design, and whether another approach would remove them. Open a design \
         finding that proposes that approach, or say in your review's summary why the design \
         holds."
    ))
}

/// Counts commits, not reviews, so reviewers of other agents that review the
/// same commit share its round, and the reviews of a series' commits share
/// one.
fn round(earlier: &[Review], head: &CommitId) -> usize {
    let heads: BTreeSet<&CommitId> = (earlier.iter())
        .filter_map(Review::asked_head)
        .chain([head])
        .collect();
    heads.len()
}

fn places(findings: &[&Thread]) -> Vec<String> {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for thread in findings {
        if let Some(code) = thread.about() {
            *counts.entry(code.latest.path.as_str()).or_default() += 1;
        }
    }
    let mut ranked: Vec<(&str, usize)> = counts.into_iter().collect();
    ranked.sort_by(|(_, a), (_, b)| b.cmp(a));
    let listed = ranked
        .iter()
        .take(MOST_PLACES)
        .map(|(path, count)| match count {
            1 => format!("{path} (1 finding)"),
            count => format!("{path} ({count} findings)"),
        });
    let mut places: Vec<String> = listed.collect();
    if ranked.len() > MOST_PLACES {
        places.push(format!("{} more files", ranked.len() - MOST_PLACES));
    }
    places
}

const MOST_PLACES: usize = 5;

#[cfg(test)]
mod tests;
