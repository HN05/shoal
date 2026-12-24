use crate::cli::{args::sessions::ResumeArgs, context::CommandContext};
use anyhow::{Result, ensure};
use shoal_workers::hosting;
use std::path::PathBuf;

use crate::{
    cli::{args::SpaceTargets, commands::queued_agents, context::Context},
    sessions::HostName,
    state::QueueState,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;

/// What the daemon's worker says of the place it had this restore run in.
pub struct Place {
    /// The worker waits for this file's removal.
    pub ran: Option<PathBuf>,
    pub opened_in: Option<HostName>,
    pub close_in: Option<HostName>,
}

impl Place {
    fn report_running(&self) {
        if let Some(ran) = &self.ran {
            // Without the removal, the worker fails the restore once it
            // stops waiting.
            let _ = std::fs::remove_file(ran);
        }
    }

    async fn record(&self, ctx: &Context, targets: &SpaceTargets) {
        let Some(space) = background_space(targets) else {
            return;
        };
        if let Some(host) = self.opened_in {
            hosting::record_owned_here(ctx.caller(), host, &space).await;
        }
        if let Some(host) = self.close_in {
            hosting::close_background_place_when_done(ctx.caller(), host, &space).await;
        }
    }
}

/// Restore the agent of the admitted `entry` in this place. A failure ends
/// the entry with its error, whichever step fails.
pub async fn start_entry(
    ctx: &CommandContext<ResumeArgs>,
    targets: SpaceTargets,
    execution: Option<ExecutionId>,
    entry: QueueEntryId,
    place: Place,
) -> Result<i32> {
    ensure!(
        !ctx.inherits_scope(),
        "resume agents outside scoped executions"
    );
    let ([space], Some(execution)) = (targets.space.as_slice(), execution) else {
        anyhow::bail!("a queued restore names one space and its stopped execution");
    };
    let _hold = queued_agents::Hold::start(&ctx.paths, &entry).await;
    place.report_running();
    // Even for a cancelled restore, whose place stays open.
    place.record(ctx, &targets).await;
    let restored = match admitted(ctx, &entry).await {
        Ok(true) => super::space::here(ctx, space.clone(), Some(execution), None).await,
        // A stop or completion since admission took it out of the queue.
        Ok(false) => anyhow::bail!("the queued restore was cancelled"),
        Err(error) => Err(error),
    };
    if let Err(error) = &restored {
        crate::queued_starts::fail(&ctx.paths, &entry, error).await;
    }
    restored
}

async fn admitted(ctx: &Context, entry: &QueueEntryId) -> Result<bool> {
    let entries = queued_agents::entries(ctx).await?;
    Ok((entries.iter()).any(|queued| queued.id == *entry && queued.state == QueueState::Starting))
}

/// The daemon's worker passes the space by its ID.
fn background_space(targets: &SpaceTargets) -> Option<SpaceId> {
    match targets.space.as_slice() {
        [space] => Some(SpaceId::from(space.to_string())),
        _ => None,
    }
}
