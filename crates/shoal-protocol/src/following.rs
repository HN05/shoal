//! How what paths reach is followed by reading it again: when to, and which
//! members left meanwhile. A live view and a saved watch both follow so.
use std::time::Duration;

use shoal_selectors::{Entities, Kind, Member, Path, Query, Section, Selector, Set};

use crate::entities::Entity;
use crate::status_lines::Line;

/// Of the members `held`, each with the sources that listed only part of
/// theirs when one last listed it, those that are not `listed` now and left:
/// a source that fails since then may still have them.
pub fn left<'h, T>(
    held: impl IntoIterator<Item = (&'h T, &'h [String])>,
    listed: impl Fn(&T) -> bool,
    partial: &[String],
) -> Vec<&'h T> {
    (held.into_iter())
        .filter(|(member, _)| !listed(member))
        .filter(|(_, before)| partial.iter().all(|source| before.contains(source)))
        .map(|(member, _)| member)
        .collect()
}

/// When what paths reach is read again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Pace {
    /// How long after a read the next one starts at the earliest, which
    /// lets a burst of commits settle.
    pub apart: Duration,
    /// How long it goes without a commit before it reads.
    pub idle: Duration,
}

/// What a read showed of an entity, as far as its pace goes.
#[derive(Debug, Clone, Copy)]
pub struct Shown<'a> {
    pub entity: &'a Entity,
    pub line: Option<&'a Line>,
    /// Whether it showed the entity's state, in its line or its details.
    pub state: bool,
}

const RECORDS: Pace = Pace {
    apart: Duration::from_millis(200),
    idle: Duration::from_secs(10),
};

/// A forge limits how often it answers.
const FORGE: Pace = Pace {
    apart: Duration::from_secs(10),
    idle: Duration::from_secs(30),
};

impl Pace {
    /// The pace of reads of `paths`, the last of which gave `shown`.
    pub fn of<'a>(paths: &[Path], shown: impl IntoIterator<Item = Shown<'a>>) -> Self {
        match paths.iter().any(path_asks_forge) || shown.into_iter().any(asked_forge) {
            true => FORGE,
            false => RECORDS,
        }
    }
}

/// Whether finding what `path` reaches may ask a forge.
fn path_asks_forge(path: &Path) -> bool {
    let entities = match &path.entities {
        Entities::Query(Query::One(selector)) => on_forge(selector.kind()),
        Entities::Query(Query::Set(set)) => set_asks_forge(set),
        Entities::Current(_) | Entities::Acting => false,
    };
    let member = match &path.member {
        Some(Member::Section(section) | Member::Entry { section, .. }) => {
            *section == Section::Branches
        }
        Some(Member::Property(_) | Member::Lease { .. } | Member::LeaseValue { .. }) | None => {
            false
        }
    };
    entities || member
}

fn set_asks_forge(set: &Set) -> bool {
    let from = set.from().map(|from: Selector| from.kind());
    let steps = set.walk().into_iter().map(|walk| walk.kind);
    from.into_iter().chain(steps).any(on_forge)
}

/// Whether a forge holds every entity of `kind`.
fn on_forge(kind: Kind) -> bool {
    match kind {
        Kind::Issue | Kind::Pr | Kind::Ci => true,
        Kind::Space
        | Kind::Machine
        | Kind::Repository
        | Kind::Alert
        | Kind::Thread
        | Kind::Approval
        | Kind::Post
        | Kind::Review => false,
    }
}

/// Whether reading what `shown` holds asked a forge.
fn asked_forge(shown: Shown<'_>) -> bool {
    match (shown.entity, shown.line) {
        (Entity::Item { .. } | Entity::ItemPost { .. } | Entity::PrReview { .. }, _) => true,
        // Its line counts its open PRs.
        (Entity::Repository { .. }, _) => shown.state,
        (Entity::Space { .. }, Some(Line::Space(space))) => !space.prs.is_empty(),
        (
            Entity::Space { .. }
            | Entity::Machine { .. }
            | Entity::Alert { .. }
            | Entity::Thread { .. }
            | Entity::Approval { .. }
            | Entity::ThreadPost { .. }
            | Entity::Review { .. },
            _,
        ) => false,
    }
}

#[cfg(test)]
mod tests;
