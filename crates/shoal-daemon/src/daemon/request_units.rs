//! Which unit of work a request is for the slow record, and the space it
//! acts for.
use std::sync::Arc;

use shoal_daemon_base::slow_record::{Counted, Owner, Unit};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{scope_tokens::ScopeToken, slow_units::UnitKind};

use super::{Manager, scope::Caller};
use crate::protocol::{ExecutionMethod, Method, Operation, Request};

/// The unit of work `request` is, named `name`, none for a connection that
/// carries other work, as an execution's or a hub member's does. It acts
/// for the space the request names by ID. A request that keeps its
/// connection, such as a wait, counts only its steps.
pub(super) fn of(request: &Request, name: &str) -> Option<Unit> {
    if carries_other_work(&request.method) {
        return None;
    }
    let counted = match request.method.holds_connection() {
        true => Counted::OwnSteps,
        false => Counted::Elapsed,
    };
    let named = match &request.method {
        Method::Operation(operation) => operation.named_space().cloned(),
        Method::Exit(_) | Method::Reattach(_) | Method::HubLink(_) => None,
    };
    Some(
        Unit::new(UnitKind::Request, name)
            .counting(counted)
            .acting_for(named),
    )
}

/// `unit` of a request sent under `scope`, which acts for the scoped
/// caller's space when nothing names another, as a refusal before its
/// caller was known or a daemon exit does.
pub(super) fn owned(unit: Unit, scope: Option<&ScopeToken>, manager: &Arc<Manager>) -> Unit {
    match scope {
        Some(token) => unit.owned_by(owner(manager.clone(), token.clone())),
        None => unit,
    }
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

/// The space of the caller `token` stands for, a space's process here or
/// one another machine vouches for; none for the user or an unknown token.
/// A vouch is read at once, since it ends with its request's answer.
pub(super) fn owner(manager: Arc<Manager>, token: ScopeToken) -> Owner {
    if let Some(vouched) = manager.hub.vouched_caller(&token) {
        let space = vouched.map(|caller| caller.space_id);
        return Box::pin(async move { space });
    }
    Box::pin(async move {
        let caller = manager.coordination.caller(&*manager, &token).await;
        caller.ok().flatten().map(|caller| caller.space_id)
    })
}

/// The space `operation` acts for: the space it names by ID, else its
/// caller's own, none for the user's request that names none by ID.
pub(super) fn acted_for(operation: &Operation, caller: Option<&Caller>) -> Option<SpaceId> {
    let named = operation.named_space().cloned();
    named.or_else(|| caller.map(|caller| caller.space_id.clone()))
}

#[cfg(test)]
mod tests;
