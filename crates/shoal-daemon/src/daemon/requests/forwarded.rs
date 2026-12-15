//! Requests another joined machine forwarded here: how one shows it, and
//! what the answer to one tells its caller of this machine.
use anyhow::Result;
use shoal_protocol::{hub::Machine, scope_tokens::ScopeToken};

use super::super::{Manager, answer::Answer};
use crate::protocol::Body;

/// This machine as the hub names it, for a request that `scope`, a vouch
/// of the machine that forwarded it here, shows came from another machine,
/// whose caller learns which machine answered; none for a request made
/// here.
pub(super) async fn answering_machine(
    manager: &Manager,
    scope: Option<&ScopeToken>,
) -> Result<Option<Machine>> {
    if !from_elsewhere(manager, scope) {
        return Ok(None);
    }
    manager.hub.this_machine(manager).await
}

/// Whether another machine forwarded the request here, which `scope`, a
/// vouch of that machine, then shows.
pub(super) fn from_elsewhere(manager: &Manager, scope: Option<&ScopeToken>) -> bool {
    scope.is_some_and(|token| manager.hub.vouched_caller(token).is_some())
}

pub(super) async fn answer(manager: &Manager, mut answer: Answer, machine: Machine) -> Answer {
    if let Answer::Body(Body::RestoredSpace(restored)) = &mut answer {
        manager
            .spaces
            .finish_forwarded_restore(manager, restored, machine.name)
            .await;
        answer
    } else {
        answer.kept_on(machine)
    }
}
