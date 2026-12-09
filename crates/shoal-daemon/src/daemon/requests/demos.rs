//! The daemon's answers to [`DemoMethod`] requests, who may send them, and what
//! each requires of the space it acts on.
use std::sync::Arc;

use anyhow::Result;
use shoal_daemon_base::callers::reach::Question;

use super::super::{
    Manager,
    answer::Answer,
    scope::{Caller, Scoped},
    target_checks::{Checked, TargetCheck},
};
use crate::protocol::{Body, DemoMethod};
use shoal_protocol::{
    demos::{DemoUse, Running},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
};

pub(super) async fn handle(
    manager: &Arc<Manager>,
    method: DemoMethod,
    caller: &Caller,
    scope: Option<&ScopeToken>,
) -> Result<Answer> {
    Ok(Answer::Body(match method {
        DemoMethod::ListDemos { workspace, .. } => {
            Body::Demos(listed(manager, workspace.as_ref(), scope).await?)
        }
        DemoMethod::StartDemo { workspace, start } => {
            // The start runs apart from its request, so a hangup never cuts
            // off a step that changes something; it ends at its next wait
            // once the answer, which holds `connected`, drops. It waits
            // without the operation guard, which those steps take.
            let (connected, client) = tokio::sync::watch::channel(());
            let (manager, caller) = (manager.clone(), caller.clone());
            let started = tokio::spawn(async move {
                (manager.demos)
                    .start(&*manager, &caller, &workspace, start, client)
                    .await
            });
            return Ok(Answer::wait(async move {
                let _connected = connected;
                Ok(started.await??.into_body(Body::Demo))
            }));
        }
        DemoMethod::RecordDemoPlace {
            workspace,
            launch,
            place,
        } => {
            (manager.demos)
                .record_place(&**manager, &workspace, launch, place)
                .await?;
            Body::Ok
        }
        DemoMethod::FailDemoStart {
            workspace,
            launch,
            error,
        } => {
            (manager.demos)
                .fail_start(&**manager, &workspace, launch, error)
                .await?;
            Body::Ok
        }
        DemoMethod::StopDemos { workspace, name } => {
            manager.demos.stop(&**manager, &workspace, name).await?;
            Body::Ok
        }
        DemoMethod::OpenDemoStream {
            workspace,
            name,
            terminal,
        } => {
            let open = manager
                .open_demo(&workspace, &name, &terminal, caller)
                .await?;
            // Another machine's stream is checked there as it goes, its
            // token here standing for its caller only while it opens.
            let scope = scope.filter(|token| manager.hub.vouched_caller(token).is_none());
            let scope = scope.cloned();
            let manager = manager.clone();
            return Ok(Answer::connection(move |stream, request_id, guard| {
                manager.relay_demo(stream, request_id, (open, scope), guard)
            }));
        }
    }))
}

impl Checked for DemoMethod {
    fn target_check(&self) -> Option<TargetCheck> {
        match self {
            Self::RecordDemoPlace { .. }
            | Self::FailDemoStart { .. }
            | Self::StopDemos { .. }
            | Self::OpenDemoStream { .. } => Some(TargetCheck::Space),
            Self::StartDemo { .. } => Some(TargetCheck::ReadyWorkspace),
            Self::ListDemos { .. } => None,
        }
    }
}

impl Scoped for DemoMethod {
    async fn scope(&mut self, _: &Manager, caller: &Caller) -> Result<Option<&mut SpaceSelector>> {
        Ok(match self {
            DemoMethod::ListDemos { workspace, .. } => Some(caller.own_by_default(workspace)),
            DemoMethod::StartDemo { workspace, .. }
            | DemoMethod::RecordDemoPlace { workspace, .. }
            | DemoMethod::FailDemoStart { workspace, .. }
            | DemoMethod::StopDemos { workspace, .. }
            | DemoMethod::OpenDemoStream { workspace, .. } => Some(workspace),
        })
    }

    fn question(&self) -> Question {
        match self {
            DemoMethod::ListDemos {
                purpose: DemoUse::Watch,
                ..
            } => Question::Read,
            DemoMethod::ListDemos {
                purpose: DemoUse::Operate,
                ..
            }
            | DemoMethod::StartDemo { .. }
            | DemoMethod::RecordDemoPlace { .. }
            | DemoMethod::FailDemoStart { .. }
            | DemoMethod::StopDemos { .. }
            | DemoMethod::OpenDemoStream { .. } => Question::Control,
        }
    }
}

/// The running demos of `workspace`, or of every workspace, each naming
/// this machine when another machine asked for them.
async fn listed(
    manager: &Manager,
    workspace: Option<&SpaceSelector>,
    scope: Option<&ScopeToken>,
) -> Result<Vec<Running>> {
    let mut demos = manager.demos.list(manager, workspace).await?;
    let machine = super::forwarded::answering_machine(manager, scope).await?;
    for demo in &mut demos {
        demo.machine.clone_from(&machine);
    }
    Ok(demos)
}

#[cfg(test)]
mod tests;
