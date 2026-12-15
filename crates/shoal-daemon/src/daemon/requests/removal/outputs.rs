use super::Manager;
use anyhow::Result;
use shoal_daemon_base::callers::{Caller, Requester};
use shoal_repositories::seed::reset::{OutputMode, OutputRequest};
use shoal_spaces::cleanup::{self, ManualCleanup, Pick, PickExt, Selection};

pub(in crate::daemon::requests) async fn authorize_named(
    manager: &Manager,
    caller: &Caller,
    outputs: &Pick,
) -> Result<()> {
    let Pick::Only(ids) = outputs else {
        return Ok(());
    };
    let mut checks = Vec::new();
    for id in ids {
        let space = manager.spaces.space_by_id(&id.clone().into()).await?;
        checks.push(
            manager
                .coordination
                .ensure_reaches(
                    manager,
                    caller,
                    &space,
                    caller.output_reset_need().question(),
                )
                .await,
        );
    }
    shoal_protocol::approvals::OutsideReach::together(checks)
}

pub(super) async fn cleanup(
    manager: &Manager,
    caller: &Caller,
    dry_run: bool,
    selection: &Selection,
) -> Result<ManualCleanup> {
    if selection.outputs == Pick::None {
        return cleanup::on_request(manager, dry_run, selection).await;
    }
    let mut targets = controlled(manager, caller, selection).await?;
    let mut report = if selection.outputs_only() {
        ManualCleanup {
            dry_run,
            ..Default::default()
        }
    } else {
        cleanup::on_request(manager, dry_run, selection).await?
    };
    if !dry_run {
        targets
            .spaces
            .retain(|space| !report.removed_ids.contains(&space.id));
    }
    let request = OutputRequest {
        spaces: targets.spaces,
        repositories: &targets.repositories,
        caller,
        named: matches!(selection.outputs, Pick::Only(_)),
        mode: OutputMode::Local { dry_run },
    };
    report.outputs = manager.repositories.cleanup_outputs(manager, request).await;
    Ok(report)
}

pub(in crate::daemon::requests) async fn controlled(
    manager: &Manager,
    caller: &Caller,
    selection: &Selection,
) -> Result<cleanup::Targets> {
    let mut targets = cleanup::Targets::of(manager, selection).await?;
    let reach = manager
        .coordination
        .reach(manager, caller, caller.output_reset_need())
        .await?;
    targets
        .spaces
        .retain(|space| reach.takes(&space.id) && selection.outputs.covers_space(&space.id));
    selection
        .outputs
        .ensure_known(targets.spaces.iter().map(|space| ("", space.id.as_str())))?;
    Ok(targets)
}

#[cfg(test)]
mod tests;
