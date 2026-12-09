use std::collections::BTreeMap;
use std::num::NonZeroU32;

use crate::reviews::Review;
use shoal_protocol::threads::Thread;

/// The question a request asks once its round of reviews of the same work
/// reaches `check_after`: whether the `earlier` reviews' findings are
/// symptoms of the design, with the round and the files they name most;
/// none before that round, when the check is off, or when no earlier
/// review raised a finding.
pub(super) fn question(earlier: &[Review], check_after: Option<NonZeroU32>) -> Option<String> {
    let first_round = usize::try_from(check_after?.get()).unwrap_or(usize::MAX);
    let round = earlier.len() + 1;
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

/// The files `findings` are about, each with its number of findings, most
/// first, at most [`MOST_PLACES`] of them.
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

/// The most files the question names, so it stays short.
const MOST_PLACES: usize = 5;

#[cfg(test)]
mod tests;
