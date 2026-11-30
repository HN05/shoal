//! Which unit of work a request is for the slow record, and the space it
//! acts for.
use shoal_daemon_base::slow_record::{Counted, Unit};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{protocol::Target, slow_units::UnitKind};

use super::scope::Caller;
use crate::protocol::{Method, Operation, Request};

/// The unit of work `request` is, named `name`, none for a connection that
/// carries other work, as an execution's or a hub member's does. A request
/// that keeps its connection, such as a wait, counts only its steps.
pub(super) fn of(request: &Request, name: &str) -> Option<Unit> {
    match &request.method {
        Method::Reattach(_) | Method::HubLink(_) => None,
        Method::Exit(_) | Method::Operation(_) => {
            let counted = match request.method.holds_connection() {
                true => Counted::OwnSteps,
                false => Counted::Elapsed,
            };
            Some(Unit::new(UnitKind::Request, name).counting(counted))
        }
    }
}

/// The space `operation` acts for: the space it names by ID, else its
/// caller's own, none for the user's request that names none by ID.
pub(super) fn acted_for(operation: &Operation, caller: Option<&Caller>) -> Option<SpaceId> {
    let named = match operation.target() {
        Some(
            Target::Space(space)
            | Target::Files(space)
            | Target::Removable(space)
            | Target::Acting(space),
        ) => space.given_id().cloned(),
        Some(Target::Item(_)) | None => None,
    };
    named.or_else(|| caller.map(|caller| caller.space_id.clone()))
}

#[cfg(test)]
mod tests;
