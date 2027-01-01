use std::sync::Arc;

use shoal_daemon_base::slow_record::{Counted, Owner, Unit};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{scope_tokens::ScopeToken, slow_units::UnitKind};

use super::{Manager, scope::Caller};
use crate::protocol::{ExecutionMethod, Method, Operation, Request};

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

pub(super) fn owned(unit: Unit, scope: Option<&ScopeToken>, manager: &Arc<Manager>) -> Unit {
    match scope {
        Some(token) => unit.owned_by(owner(manager.clone(), token.clone())),
        None => unit,
    }
}

fn carries_other_work(method: &Method) -> bool {
    matches!(
        method,
        Method::Reattach(_)
            | Method::HubLink(_)
            | Method::Operation(Operation::Execution(ExecutionMethod::Execute { .. }))
    )
}

pub(super) fn owner(manager: Arc<Manager>, token: ScopeToken) -> Owner {
    if let Some(vouched) = manager.hub.vouched_caller(&token) {
        let space = vouched.space_id.unless_root();
        return Box::pin(async move { space });
    }
    Box::pin(async move {
        let caller = manager.coordination.caller(&*manager, &token).await;
        caller.ok().flatten().map(|caller| caller.space_id)
    })
}

pub(super) fn acted_for(operation: &Operation, caller: &Caller) -> Option<SpaceId> {
    let named = operation.named_space().cloned();
    named.or_else(|| caller.space_id.clone().unless_root())
}

#[cfg(test)]
mod tests;
