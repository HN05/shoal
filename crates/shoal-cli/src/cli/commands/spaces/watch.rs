//! `shoal watch`, which waits across daemon restarts.
use crate::cli::{args::items::WatchArgs, context::CommandContext};
use std::{ffi::OsString, time::Duration};

use anyhow::Result;
use tokio::time::Instant;

use crate::client::items;
use crate::client::output::alerts;
use shoal_protocol::space_names::SpaceSelector;

pub(in crate::cli::commands) async fn watch_items(
    ctx: &CommandContext<WatchArgs>,
    workspace: SpaceSelector,
    selection: crate::forge::items::link::Selection,
    repository: Option<shoal_ids::repository_ids::RepositoryId>,
    timeout: Option<u64>,
    resumed: bool,
) -> Result<i32> {
    // The installed release continues the wait after an upgrade.
    let executable = crate::installed::Executable::current();
    let deadline = timeout.map(|timeout| Instant::now() + Duration::from_secs(timeout));
    let updates = items::await_updates(
        &ctx.paths, &workspace, selection, repository, deadline, resumed,
    )
    .await
    .map_err(|error| {
        executable.resume_or(error, || resume_watch_arguments(&workspace, deadline))
    })?;
    let empty = updates.updates.is_empty() && updates.alerts.is_empty();
    let deliveries: Vec<_> = (updates.updates.iter())
        .map(|update| update.delivery.clone())
        .collect();
    let messages: Vec<_> = (updates.alerts.iter())
        .map(shoal_protocol::alerts::MarkedAlert::of)
        .collect();
    ctx.show(updates, |updates| {
        for alert in &updates.alerts {
            outln!(
                "Alert: {}",
                alerts::hanging_indent(&alerts::shown(alert), "       ")
            );
        }
        for update in &updates.updates {
            outln!("{update}");
        }
        if updates.timed_out {
            outln!("No item updates before timeout.");
        }
        if updates.superseded {
            outln!("A newer wait in this workspace receives the updates.");
        }
    })?;
    crate::stdout::flush()?;
    if empty {
        return Ok(0);
    }
    crate::client::agent_updates::acknowledge(
        &ctx.paths,
        workspace.clone(),
        deliveries,
        messages,
        Vec::new(),
    )
    .await?;
    Ok(0)
}

/// The installed release continues the wait after an upgrade restarted the
/// daemon. A wait an earlier release handed over names its workspace the
/// earlier way, which the space replaces.
fn resume_watch_arguments(space: &SpaceSelector, deadline: Option<Instant>) -> Vec<OsString> {
    use crate::installed::arguments::{arguments, replace_option, with_flag, without_option};
    let resumed = without_option(arguments(), "--workspace");
    let resumed = without_option(resumed, "-s");
    let mut resumed = replace_option(resumed, "--space", &space.to_string());
    if let Some(seconds) = items::seconds_left(deadline) {
        resumed = replace_option(resumed, "--timeout", &seconds.to_string());
    }
    with_flag(resumed, "--resume")
}
