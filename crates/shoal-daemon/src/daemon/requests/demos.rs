mod access;

use std::sync::Arc;

use anyhow::Result;
use shoal_protocol::{
    attaching::Terminal,
    demos::{Running, Start},
    protocol::{Body, DemoMethod},
    scope_tokens::ScopeToken,
    space_names::SpaceSelector,
};

use crate::daemon::{Manager, answer::Answer, scope::Caller};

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
        DemoMethod::ReadDemoScreen {
            workspace,
            name,
            lines,
        } => Body::DemoScreen(
            (manager.demos)
                .screen(&**manager, &workspace, &name, lines)
                .await?,
        ),
        DemoMethod::SendDemoKeys {
            workspace,
            name,
            keys,
        } => {
            (manager.demos)
                .send_keys(&**manager, &workspace, &name, &keys)
                .await?;
            Body::Ok
        }
        DemoMethod::StartDemo { workspace, start } => {
            return Ok(start_demo(manager, caller, workspace, start));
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
            return open_stream(manager, caller, scope, &workspace, &name, &terminal).await;
        }
    }))
}

fn start_demo(
    manager: &Arc<Manager>,
    caller: &Caller,
    workspace: SpaceSelector,
    start: Start,
) -> Answer {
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
    Answer::wait(async move {
        let _connected = connected;
        Ok(started.await??.into_body(Body::Demo))
    })
}

async fn open_stream(
    manager: &Arc<Manager>,
    caller: &Caller,
    scope: Option<&ScopeToken>,
    workspace: &SpaceSelector,
    name: &str,
    terminal: &Terminal,
) -> Result<Answer> {
    let open = manager.open_demo(workspace, name, terminal, caller).await?;
    // Another machine's stream is checked there as it goes, its
    // token here standing for its caller only while it opens.
    let scope = scope.filter(|token| manager.hub.vouched_caller(token).is_none());
    let scope = scope.cloned();
    let manager = manager.clone();
    Ok(Answer::connection(move |stream, request_id, guard| {
        manager.relay_demo(stream, request_id, (open, scope), guard)
    }))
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
