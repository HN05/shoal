use anyhow::Result;

use crate::cli::{
    args::sessions::QueueArgs,
    commands::{listing::ListFilter, queued_agents},
    context::CommandContext,
    ui,
};

pub(super) async fn list(
    ctx: &CommandContext<QueueArgs>,
    repository: Option<String>,
) -> Result<i32> {
    let filter = ListFilter::resolve(ctx, repository, Vec::new()).await?;
    let mut queues = queued_agents::listed(ctx, &filter).await?;
    ui::group_queue(&mut queues);
    let rows = queued_agents::rows(ctx, &queues.entries, &queues.pooled, true).await?;
    let lines = ui::queue_lines(&queues, rows);
    ctx.show(queues, |queues| {
        if queues.entries.is_empty() && queues.pooled.is_empty() {
            outln!("No queued agents");
        }
        for line in lines {
            outln!("{line}");
        }
        for line in ui::unreachable_queue_lines(queues) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}
