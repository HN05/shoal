use std::time::Duration;

use shoal_protocol::entities::Entity;
use shoal_protocol::status_lines::Line;
use shoal_selectors::{Entities, Kind, Member, Path, Query, Section, Selector, Set};

use crate::output::view::{Details, EntityView};

/// When a live view reads again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Pace {
    /// How long after a read the next one starts at the earliest, which
    /// lets a burst of commits settle.
    pub apart: Duration,
    /// How long it goes without a commit before it reads.
    pub idle: Duration,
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
    /// The pace of a view of `paths`, which showed `shown` last.
    pub fn of(paths: &[Path], shown: &[EntityView]) -> Self {
        match paths.iter().any(path_asks_forge) || shown.iter().any(view_asks_forge) {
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
        Entities::Current(_) => false,
    };
    let member = match &path.member {
        Some(Member::Section(section) | Member::Entry { section, .. }) => {
            *section == Section::Branches
        }
        Some(Member::Property(_)) | None => false,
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

/// Whether reading what `view` shows asked a forge.
fn view_asks_forge(view: &EntityView) -> bool {
    let line = match &view.details {
        Some(Details::Overview(overview)) => Some(&overview.line.line),
        _ => view.line.as_ref(),
    };
    let shows_state = line.is_some() || view.details.is_some();
    match (&view.entity, line) {
        (Entity::Item { .. } | Entity::ItemPost { .. } | Entity::PrReview { .. }, _) => true,
        // Its line counts its open PRs.
        (Entity::Repository { .. }, _) => shows_state,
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
