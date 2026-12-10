//! Stopping the spaces other joined machines run. The hub holds a stop while
//! the machine is offline.
use anyhow::Result;
use shoal_protocol::{
    hub::{
        directory::{Listed, SpaceSummary},
        routing::Queued,
    },
    space_names::SpaceSelector,
};
use shoal_selectors::Selector;

use crate::{
    cli::{args::lifecycle::StopArgs, context::CommandContext, output::Style},
    client::output::agents::SpaceStopped,
    protocol::{QueuedLaunches, UntrackedProcesses},
};

pub(super) async fn stop_one(
    ctx: &CommandContext<StopArgs>,
    space: &Listed,
    yes: bool,
) -> Result<Option<Queued>> {
    let selector = SpaceSelector::id(&space.space.id);
    // A process here is none of that machine's.
    let processes = UntrackedProcesses::Stop { requester: None };
    let stopped = super::stop(ctx, &selector, yes, QueuedLaunches::Cancel, processes).await;
    let stopped = match stopped {
        Ok(stopped) => stopped,
        Err(error) => return error.downcast::<Queued>().map(Some),
    };
    let message = stopped_message(&space.space);
    let report = SpaceStopped {
        stopped: true,
        saved: stopped.saved,
        other_processes: stopped.other_processes,
        cancelled: stopped.cancelled,
        cancelled_run: stopped.cancelled_run,
    };
    ctx.emit_styled(Style::Success, &message, report)?;
    Ok(None)
}

/// A pooled space has no machine yet: its stop keeps its start in the hub's
/// pool until a resume.
fn stopped_message(space: &SpaceSummary) -> String {
    let name = &space.name;
    match space.pooled {
        true => format!(
            "Stopped {name} in the hub's pool, where no machine claims it until shoal resume {}",
            Selector::from(space.number)
        ),
        false => format!("Stopped {name} on its machine"),
    }
}

#[cfg(test)]
mod tests;
