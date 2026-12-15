//! The daemon's answers to [`SubscriptionMethod`] requests, who may send them,
//! and what each requires of the space it acts on.
use shoal_daemon_base::callers::reach::Need;
use shoal_protocol::scope_tokens::ScopeToken;
use std::sync::Arc;

use anyhow::Result;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    subscriptions,
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::SubscriptionMethod;
use shoal_protocol::space_names::SpaceSelector;

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: SubscriptionMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    let SubscriptionMethod::Subscribe {
        topics,
        log,
        open_items,
    } = method;
    let asked = subscriptions::Asked {
        topics,
        log,
        open_items,
    };
    // The relay checks the original scope. Its vouch expires with the first frame.
    let remote = super::forwarded::from_elsewhere(manager, scope);
    let scope = scope.filter(|_| !remote);
    let keeper = if remote {
        manager.hub.this_machine(&**manager).await?
    } else {
        None
    };
    let subscriber = subscriptions::Subscriber {
        manager: manager.clone(),
        caller: caller.clone(),
        keeper,
        scope: scope.cloned(),
    };
    Ok(Answer::connection(move |stream, request_id, guard| {
        subscriber.run(stream, request_id, asked, guard)
    }))
}

impl Checked for SubscriptionMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::Subscribe { .. } => None,
        }
    }
}

/// A scoped caller subscribes to what its scope reaches, which the
/// subscription narrows to it, and to the log of a space it may read.
impl Scoped for SubscriptionMethod {
    async fn scope(
        &mut self,
        manager: &Manager,
        caller: &Caller,
    ) -> Result<Option<&mut SpaceSelector>> {
        let SubscriptionMethod::Subscribe { log, .. } = self;
        if let Some(log) = log {
            manager.narrow_to_log(caller, &mut log.space).await?;
        }
        Ok(None)
    }

    fn need(&self) -> Need {
        Need::Control
    }
}
