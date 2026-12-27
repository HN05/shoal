//! What the turns of an agent change of what a watch sees. An alert of a
//! watch starts a turn, so a watch that told of the turns of a space woken
//! by watches could wake it, or another one, without end.
use shoal_ids::space_ids::SpaceId;
use shoal_selectors::{
    Entities, Filter, Kind, Member, Path, Predicate, Property, Query, Section, Selector, Walk, Way,
};
use shoal_store::State;

use crate::records;

/// Whether the space `id` has watches, whose alerts start turns of its
/// agent.
pub fn woken(state: &State, id: &SpaceId) -> bool {
    !records::watches_of(state, id).is_empty()
}

/// Whether the turns of a space's agent change if `path` reaches the space,
/// or what it shows of it.
pub fn follows(path: &Path) -> bool {
    let shows = path.kind() == Some(Kind::Space)
        && match &path.member {
            Some(Member::Property(property)) => *property == Property::State,
            Some(Member::Section(section) | Member::Entry { section, .. }) => matches!(
                section,
                Section::Sessions
                    | Section::Edits
                    | Section::Diff
                    | Section::Cleanup
                    | Section::Checkpoints
            ),
            Some(Member::Lease { .. } | Member::LeaseValue { .. }) | None => false,
        };
    shows || steps(path).last().is_some_and(picks_by_turns)
}

/// Why a space may not save a watch of `path`; none where it may. `own`
/// says that the path starts from the space itself.
pub(crate) fn refusal(path: &Path, own: bool) -> Option<String> {
    let steps = steps(path);
    let reads_agents = |step: &Walk| {
        (step.predicate.as_ref())
            .is_some_and(|condition| condition.properties().contains(&Property::Agents))
    };
    if own && names_its_root(path) {
        return Some(format!(
            "{path} is of the space that would watch it, which knows what it does itself; \
             watch what it reaches, such as its PRs or the spaces below it"
        ));
    }
    if always_changes(path) || steps.iter().any(reads_agents) {
        return Some(format!(
            "{path} changes with every turn of an agent, so its alerts would wake the space \
             without end; watch a condition, such as m[memory/free<10GiB]"
        ));
    }
    let (_, before) = steps.split_last()?;
    before.iter().any(picks_by_turns).then(|| {
        format!(
            "{path} goes on from spaces picked by the turns of their agents, so its alerts could \
             wake the space without end; pick them by what they come to, such as s:-done"
        )
    })
}

/// Whether the entity `path` starts from, a space, is all it reaches.
fn names_its_root(path: &Path) -> bool {
    match &path.entities {
        Entities::Query(Query::One(selector)) => matches!(selector, Selector::Space(_)),
        Entities::Query(Query::Set(set)) => {
            matches!(set.from(), Some(Selector::Space(_)))
                && set.walk().iter().all(|step| step.way == Way::Itself)
        }
        Entities::Current(_) | Entities::Acting => false,
    }
}

fn steps(path: &Path) -> Vec<Walk> {
    match &path.entities {
        Entities::Query(Query::Set(set)) => set.walk(),
        Entities::Query(Query::One(_)) | Entities::Current(_) | Entities::Acting => Vec::new(),
    }
}

fn always_changes(path: &Path) -> bool {
    match &path.member {
        Some(Member::Property(property)) => {
            matches!(property, Property::Agents | Property::MemoryFree)
        }
        Some(Member::Section(section) | Member::Entry { section, .. }) => match section {
            Section::Usage => path.kind() != Some(Kind::Ci),
            Section::Queue => true,
            _ => false,
        },
        Some(Member::Lease { .. } | Member::LeaseValue { .. }) | None => false,
    }
}

/// Whether a step keeps spaces by what their agents do right now.
fn picks_by_turns(step: &Walk) -> bool {
    let by_state = || {
        (step.predicate.iter())
            .flat_map(Predicate::properties)
            .any(|property| property == Property::State)
    };
    step.kind == Kind::Space && (step.named().into_iter().any(of_a_turn) || by_state())
}

fn of_a_turn(state: Filter) -> bool {
    matches!(
        state,
        Filter::Working
            | Filter::Waiting
            | Filter::Idle
            | Filter::Stopped
            | Filter::Queued
            | Filter::Ready
    )
}

#[cfg(test)]
mod tests;
