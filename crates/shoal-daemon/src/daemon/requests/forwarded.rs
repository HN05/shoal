use anyhow::Result;
use shoal_protocol::{hub::Machine, scope_tokens::ScopeToken};

use super::super::{Manager, answer::Answer};
use crate::protocol::Body;

pub(super) async fn answering_machine(
    manager: &Manager,
    scope: Option<&ScopeToken>,
) -> Result<Option<Machine>> {
    if !from_elsewhere(manager, scope) {
        return Ok(None);
    }
    manager.hub.this_machine(manager).await
}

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
