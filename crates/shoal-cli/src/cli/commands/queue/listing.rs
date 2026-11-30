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
    let queues = queued_agents::listed(ctx, &filter).await?;
    let rows = queued_agents::rows(ctx, &queues.entries).await?;
    ctx.show(queues, |queues| {
        if rows.is_empty() {
            outln!("No queued agents");
        }
        for (listed, row) in queues.entries.iter().zip(rows) {
            outln!("{}  {row}", listed.entry.id);
        }
        for line in ui::unreachable_queue_lines(queues) {
            outln!("{line}");
        }
    })?;
    Ok(0)
}
