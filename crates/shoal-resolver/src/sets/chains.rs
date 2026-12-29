use std::collections::{BTreeSet, HashMap, HashSet};

use anyhow::Result;
use futures_util::future::{BoxFuture, FutureExt as _};
use futures_util::{StreamExt as _, stream};
use shoal_selectors::{Filter, Kind, Predicate, Property, Relation, Selector, Value, Walk, Way};

use super::graph::Candidate;
use super::steps::{self, ReadElsewhere, Stepping};
use crate::lines::Describing;

const CONCURRENT_STEPS: usize = 8;

/// What a step does with a member whose repository only other machines
/// register, where it needs that repository's forge: a named entity
/// refuses the set, and a member an earlier step reached is left out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Elsewhere {
    Refuse,
    LeaveOut,
}

/// What a condition does with a member whose properties cannot be read. A
/// named entity refuses the set, since an empty one says that the entity is
/// in another state. A listed member is left out, with a note.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Unread {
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
        Way::Itself => itself_each(at, from, elsewhere).await?,
        Way::To(_) => step_each(at, relation(walk), from, elsewhere).await?,
        Way::Down(kind) => {
            let reached = step_each(at, relation(walk), from, elsewhere).await?;
            descendants(at, kind, reached).await?
        }
        Way::Up => parents_of_each(at, from, elsewhere).await?,
    };
    kept(at, walk, found).await
}

fn relation(walk: &Walk) -> Relation {
    walk.relation
        .expect("a step to a kind after an entity takes a relation")
}

/// `found` without repeats and what the filters and the condition of
/// `walk` leave out.
pub(crate) async fn kept(
    at: &Stepping<'_>,
    walk: &Walk,
    found: Vec<Candidate>,
) -> Result<Vec<Candidate>> {
    let mut seen = HashSet::new();
    let found = found
        .into_iter()
        .filter(|candidate| seen.insert(candidate.selector));
    let found = match &walk.filters {
        Some(filters) => found
            .filter(|candidate| filters.keeps(|filter| candidate.holds.contains(&filter)))
            .collect(),
        None => found.collect(),
    };
    match &walk.predicate {
        Some(predicate) => {
            let unread = match walk.way {
                Way::Itself => Unread::Refuse,
                Way::To(_) | Way::Down(_) | Way::Up => Unread::LeaveOut,
            };
            conditioned(at, predicate, found, unread).await
        }
        None => Ok(found),
    }
}

fn in_state(candidate: &Candidate) -> impl Fn(Filter) -> bool + '_ {
    move |filter| candidate.holds.contains(&filter)
}

/// The members of `found` that `predicate` keeps, reading the properties
/// it compares a few members at a time.
async fn conditioned(
    at: &Stepping<'_>,
    predicate: &Predicate,
    found: Vec<Candidate>,
    unread: Unread,
) -> Result<Vec<Candidate>> {
    let properties = predicate.properties();
    if properties.is_empty() {
        let holds = |candidate: &Candidate| predicate.holds(&in_state(candidate), &|_| None);
        return Ok(found.into_iter().filter(holds).collect());
    }
    let describing = at.describing();
    let reads: Vec<BoxFuture<'_, Result<Values>>> = (found.iter())
        .map(|candidate| values(&describing, candidate, &properties).boxed())
        .collect();
    let read: Vec<Result<Values>> = stream::iter(reads)
        .buffered(CONCURRENT_STEPS)
        .collect()
        .await;
    let mut kept = Vec::new();
    let mut left_out = BTreeSet::new();
    for (candidate, values) in found.into_iter().zip(read) {
        match values {
            Ok(values) => {
                let value = |property| values.get(&property).cloned().flatten();
                if predicate.holds(&in_state(&candidate), &value) {
                    kept.push(candidate);
                }
            }
            Err(error) if unread == Unread::Refuse => return Err(error),
            Err(error) => {
                left_out.insert(format!("{}: {error:#}", candidate.selector));
            }
        }
    }
    for member in left_out {
        at.leave_out(format!(
            "the condition [{predicate}] could not read the properties of {member}, so the set leaves it out"
        ));
    }
    Ok(kept)
}

type Values = HashMap<Property, Option<Value>>;

async fn values(
    describing: &Describing<'_>,
    candidate: &Candidate,
    properties: &[Property],
) -> Result<Values> {
    let held = describing.held(candidate).await?;
    (properties.iter())
        .map(|&property| Ok((property, held.value(property)?)))
        .collect()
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

async fn itself_each(
    at: &Stepping<'_>,
    from: &[Candidate],
    elsewhere: Elsewhere,
) -> Result<Vec<Candidate>> {
    let steps = (from.iter())
        .map(|candidate| steps::itself(at, candidate).boxed())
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
