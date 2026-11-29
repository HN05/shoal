use anyhow::Result;

use crate::cli::{
    args::sessions::QueueArgs,
    commands::{listing::ListFilter, queued_agents},
    context::CommandContext,
};

pub(super) async fn list(
    ctx: &CommandContext<QueueArgs>,
    repository: Option<String>,
) -> Result<i32> {
    let filter = ListFilter::resolve(ctx, repository, Vec::new()).await?;
    let entries = queued_agents::listed(ctx, &filter).await?;
    let rows = queued_agents::rows(ctx, &entries).await?;
    ctx.show(entries, |entries| {
        if rows.is_empty() {
            outln!("No queued agents");
        }
        for (entry, row) in entries.iter().zip(rows) {
            outln!("{}  {row}", entry.id);
        }
    })?;
    Ok(0)
}
