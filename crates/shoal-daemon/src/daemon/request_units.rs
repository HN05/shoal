//! Which unit of work a request is for the slow record, and the space it
//! acts for.
use shoal_daemon_base::slow_record::{self, Counted, Unit};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{protocol::Target, scope_tokens::ScopeToken, slow_units::UnitKind};

use super::{Manager, scope::Caller};
use crate::protocol::{ExecutionMethod, Method, Operation, Request};

/// The unit of work `request` is, named `name`, none for a connection that
/// carries other work, as an execution's or a hub member's does. A request
/// that keeps its connection, such as a wait, counts only its steps.
pub(super) fn of(request: &Request, name: &str) -> Option<Unit> {
    if carries_other_work(&request.method) {
        return None;
    }
    let counted = match request.method.holds_connection() {
        true => Counted::OwnSteps,
        false => Counted::Elapsed,
    };
    Some(Unit::new(UnitKind::Request, name).counting(counted))
}

/// Whether `method` opens a connection that carries work of its own for as
/// long as it lasts: an execution's, new or reattached, or a hub member's.
fn carries_other_work(method: &Method) -> bool {
    matches!(
        method,
        Method::Reattach(_)
            | Method::HubLink(_)
            | Method::Operation(Operation::Execution(ExecutionMethod::Execute { .. }))
    )
}

/// Record the space the request `operation` from `scope` acts for, which a
/// refusal before its caller was known left unattributed: its caller is a
/// space's process here or one another machine vouches for. It reads the
/// token's caller only here, so that a request that passes reads it once.
pub(super) async fn attribute_refused(
    manager: &Manager,
    operation: &Operation,
    scope: Option<&ScopeToken>,
) {
    let caller = match scope {
        Some(token) => (super::scope::caller_of(manager, token).await)
            .ok()
            .flatten(),
        None => None,
    };
    if let Some(space) = acted_for(operation, caller.as_ref()) {
        slow_record::acts_for(space);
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
