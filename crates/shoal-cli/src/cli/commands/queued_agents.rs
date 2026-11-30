//! The agent queue's entries as `shoal start`, `list` and `queue` use them.
use crate::client::output::starts::Started;

use anyhow::Result;

use super::listing::ListFilter;
use crate::client::queue;
use crate::{
    cli::{
        context::{CommandContext, Context},
        leaf::Prints,
        output::Palette,
        ui,
    },
    model::QueueEntry,
    state::{QueueKind, QueueState},
};
use shoal_ids::queue_entry_ids::QueueEntryId;

pub(super) use crate::client::queue::Hold;

/// Run the launch `entry`, which this process marked starting for itself,
/// here, holding its slot until its agent takes it over.
pub(super) async fn run_here<C: Prints<Started>>(
    ctx: &CommandContext<C>,
    entry: &QueueEntryId,
) -> Result<i32> {
    shoal_workers::starts::run_entry(ctx, entry, None).await
}

pub(super) async fn entries(ctx: &Context) -> Result<Vec<QueueEntry>> {
    queue::entries(&ctx.paths).await
}

/// `launch` as the queue has it now, gone once its agent started.
pub(super) async fn current(ctx: &Context, launch: &QueueEntry) -> Result<Option<QueueEntry>> {
    let entries = entries(ctx).await?;
    Ok(entries.into_iter().find(|entry| entry.id == launch.id))
}

pub(super) async fn listed(ctx: &Context, filter: &ListFilter) -> Result<Vec<QueueEntry>> {
    let mut entries = entries(ctx).await?;
    entries.retain(|entry| filter.keeps_entry(entry));
    Ok(entries)
}

/// Text rows for `entries`; JSON output needs none.
pub(super) async fn rows(ctx: &Context, entries: &[QueueEntry]) -> Result<Vec<String>> {
    if ctx.json || entries.is_empty() {
        return Ok(Vec::new());
    }
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    Ok(ui::queue_rows(
        entries,
        &repositories,
        Palette::stdout(ctx.json),
    ))
}

/// Remove `selector` from the queue when it is a waiting launch's ID; `None`
/// leaves it to the space's removal or stop, which a starting entry belongs
/// to.
pub(super) async fn remove<C: Prints<QueueEntry>>(
    ctx: &CommandContext<C>,
    selector: &str,
) -> Result<Option<i32>> {
    let found = entries(ctx).await?.into_iter().any(|entry| {
        entry.kind == QueueKind::Launch && entry.state == QueueState::Queued && entry.id == selector
    });
    if !found {
        return Ok(None);
    }
    let entry = queue::remove(&ctx.paths, selector.to_owned(), None).await?;
    ctx.emit(
        &format!("Removed {} from the agent queue", entry.name),
        entry,
    )?;
    Ok(Some(0))
}
