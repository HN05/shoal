use std::collections::{BTreeSet, HashSet};

use anyhow::Result;
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, stream};
use shoal_selectors::{Kind, Relation, Selector, Walk, Way};

use super::graph::Candidate;
use super::steps::{self, ReadElsewhere, Stepping};

const CONCURRENT_STEPS: usize = 8;

/// What a step does with a member whose repository only other machines
/// register, where it needs that repository's forge: a named entity
/// refuses the set, and a member an earlier step reached is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Elsewhere {
    Refuse,
    LeaveOut,
}

/// The members `walk` reaches from the members `from` of the step before
/// it, each once, that its filters keep.
pub(crate) async fn walk(
    at: &Stepping<'_>,
    walk: &Walk,
    from: &[Candidate],
    elsewhere: Elsewhere,
) -> Result<Vec<Candidate>> {
    let found = match walk.way {
        Way::To(_) => step_each(at, relation(walk), from, elsewhere).await?,
        Way::Down(kind) => {
            let reached = step_each(at, relation(walk), from, elsewhere).await?;
            descendants(at, kind, reached).await?
        }
        Way::Up => parents_of_each(at, from, elsewhere).await?,
    };
    Ok(kept(walk, found))
}

fn relation(walk: &Walk) -> Relation {
    walk.relation
        .expect("a step to a kind after an entity takes a relation")
}

/// `found` without repeats and what the filters of `walk` leave out.
pub(crate) fn kept(walk: &Walk, found: Vec<Candidate>) -> Vec<Candidate> {
    let mut seen = HashSet::new();
    let found = found
        .into_iter()
        .filter(|candidate| seen.insert(candidate.selector));
    match &walk.filters {
        Some(filters) => found
            .filter(|candidate| filters.keeps(|filter| candidate.holds.contains(&filter)))
            .collect(),
        None => found.collect(),
    }
}

async fn step_each(
    at: &Stepping<'_>,
    relation: Relation,
    from: &[Candidate],
    elsewhere: Elsewhere,
) -> Result<Vec<Candidate>> {
    let steps = (from.iter())
        .map(|candidate| steps::step(at, relation, candidate.selector, &candidate.entity).boxed())
        .collect();
    together(at, steps, elsewhere).await
}

async fn parents_of_each(
    at: &Stepping<'_>,
    from: &[Candidate],
    elsewhere: Elsewhere,
) -> Result<Vec<Candidate>> {
    let steps = (from.iter())
        .map(|candidate| steps::parents(at, candidate).boxed())
        .collect();
    together(at, steps, elsewhere).await
}

/// What each of `steps` reaches, a few at a time. Boxed, each step is a
/// `Send` future the daemon's tasks can hold.
async fn together(
    at: &Stepping<'_>,
    steps: Vec<BoxFuture<'_, Result<Vec<Candidate>>>>,
    elsewhere: Elsewhere,
) -> Result<Vec<Candidate>> {
    let reached: Vec<Result<Vec<Candidate>>> = stream::iter(steps)
        .buffered(CONCURRENT_STEPS)
        .collect()
        .await;
    let mut found = Vec::new();
    let mut unread = BTreeSet::new();
    for reached in reached {
        match reached {
            Ok(mut members) => found.append(&mut members),
            Err(error) => match error.downcast_ref::<ReadElsewhere>() {
                Some(read) if elsewhere == Elsewhere::LeaveOut => {
                    unread.insert(read.to_string());
                }
                _ => return Err(error),
            },
        }
    }
    for read in unread {
        at.leave_out(format!(
            "{read}, so the set leaves out what its members there reach"
        ));
    }
    Ok(found)
}

/// `reached` and the children of each in the hierarchy of `kind`, down to
/// the last generation. Each is stepped from once, so a hierarchy whose
/// records loop ends.
async fn descendants(
    at: &Stepping<'_>,
    kind: Kind,
    reached: Vec<Candidate>,
) -> Result<Vec<Candidate>> {
    let children = kind.children().expect("`//` follows a kind's hierarchy");
    let mut seen: HashSet<Selector> = HashSet::new();
    let mut found = Vec::new();
    let mut generation = reached;
    while !generation.is_empty() {
        generation.retain(|candidate| seen.insert(candidate.selector));
        let next = step_each(at, children, &generation, Elsewhere::LeaveOut).await?;
        found.append(&mut generation);
        generation = next;
    }
    Ok(found)
}
