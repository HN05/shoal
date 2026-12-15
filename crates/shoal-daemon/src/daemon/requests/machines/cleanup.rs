use super::{Caller, MachineMethod, Manager};
use crate::daemon::requests::removal::outputs;
use anyhow::{Context as _, Result, ensure};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::{
    cleanup::{
        ManualCleanup, Pick, Selection,
        machine::{Recovery, Request, Resource},
    },
    hub::Member,
    protocol::Operation,
};
use shoal_repositories::seed::reset::{OutputMode, OutputRequest};
use std::path::PathBuf;

mod caches;
mod disks;

pub(super) async fn run(
    manager: &Manager,
    caller: &Caller,
    mut request: Request,
) -> Result<ManualCleanup> {
    let named = request.machine.take();
    if let Some(member) = manager.hub.other_machine(manager, named.as_deref()).await? {
        return forward(manager, caller, &member, request).await;
    }
    local(manager, caller, request).await
}

async fn forward(
    manager: &Manager,
    caller: &Caller,
    member: &Member,
    mut request: Request,
) -> Result<ManualCleanup> {
    request.requester = 0;
    let method = MachineMethod::CleanMachine(Box::new(request));
    let body = manager
        .hub
        .ask_machine(manager, member, Operation::Machine(method), caller)
        .await
        .with_context(|| format!("cleanup on machine {} ({})", member.name, member.id))?;
    ManualCleanup::try_from(body)
}

async fn local(manager: &Manager, caller: &Caller, request: Request) -> Result<ManualCleanup> {
    let mut recovery = Recovery::default();
    recovery.plan.machine = manager.hub.this_machine(manager).await?;
    if let Some(plan) = &request.confirmed {
        ensure!(
            plan.machine == recovery.plan.machine,
            "the cleanup destination changed. Preview cleanup again"
        );
        manager.gates.admit()?;
    }
    let mut report = ManualCleanup {
        dry_run: request.confirmed.is_none(),
        ..Default::default()
    };
    let paths = match &request.resource {
        Resource::Outputs(ids) => {
            reset(manager, caller, ids, &request, &mut recovery, &mut report).await?
        }
        Resource::Caches => {
            caches::clean(manager, caller, &request, &mut recovery, &mut report).await?
        }
    };
    if let Some(plan) = request.confirmed {
        recovery.plan = plan;
    }
    recovery.disks = disks::sample(manager, paths).await?;
    report.recovery = Some(Box::new(recovery));
    Ok(report)
}

async fn reset(
    manager: &Manager,
    caller: &Caller,
    ids: &[SpaceId],
    request: &Request,
    recovery: &mut Recovery,
    report: &mut ManualCleanup,
) -> Result<Vec<PathBuf>> {
    let mut targets = selected_outputs(manager, caller, ids, request).await?;
    let mode = if let Some(plan) = &request.confirmed {
        targets
            .spaces
            .retain(|space| plan.outputs.contains_key(&space.id));
        ensure!(
            targets.spaces.len() == plan.outputs.len(),
            "a workspace left the cleanup selection. Preview cleanup again"
        );
        OutputMode::Confirmed(&plan.outputs)
    } else {
        OutputMode::Preview(&mut recovery.plan.outputs)
    };
    let paths = targets
        .spaces
        .iter()
        .filter_map(|space| space.worktree().map(|tree| tree.path.clone()))
        .collect();
    let reset = OutputRequest {
        spaces: targets.spaces,
        repositories: &targets.repositories,
        caller,
        pid: request.requester,
        named: !ids.is_empty(),
        mode,
    };
    report.outputs = manager.repositories.cleanup_outputs(manager, reset).await;
    Ok(paths)
}

async fn selected_outputs(
    manager: &Manager,
    caller: &Caller,
    ids: &[SpaceId],
    request: &Request,
) -> Result<shoal_spaces::cleanup::Targets> {
    let selection = Selection {
        repository: request.repository.clone(),
        outputs: if !ids.is_empty() {
            Pick::Only(ids.iter().map(ToString::to_string).collect())
        } else {
            Pick::All
        },
        ..Default::default()
    };
    outputs::authorize_named(manager, caller, &selection.outputs).await?;
    outputs::controlled(manager, caller, &selection).await
}

#[cfg(test)]
mod tests;
