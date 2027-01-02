use crate::client::output::starts::Started;
use shoal_protocol::reach::Question;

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
    model::{Everywhere, HiddenSpaces, MachineEntry, QueueEntry, Queues},
    state::{QueueKind, QueueState},
};
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::model::PooledEntry;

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

/// This machine's entries, with the commands, seed builds and CI jobs it
/// runs.
pub(super) async fn here(ctx: &Context) -> Result<Queues> {
    queue::on_machine(&ctx.paths, shoal_protocol::hub::Location::Here).await
}

pub(super) async fn everywhere(ctx: &Context) -> Result<Queues> {
    queue::everywhere(&ctx.paths).await
}

pub(super) async fn listed(
    ctx: &Context,
    filter: &ListFilter,
    machine: Option<&shoal_protocol::hub::SelectedMachine>,
) -> Result<Queues> {
    let mut queues = match machine {
        None => everywhere(ctx).await?,
        Some(machine) => queue::on_machine(&ctx.paths, machine.location.clone()).await?,
    };
    (queues.entries).retain(|listed| filter.keeps_machine_entry(listed));
    (queues.pooled).retain(|pooled| filter.keeps_pooled(pooled));
    (queues.running).retain(|build| filter.keeps_running(build));
    (queues.bids).retain(|bid| filter.keeps_bid(bid));
    Ok(queues)
}

/// Text rows for `entries`, then for the starts in the hub's `pooled`,
/// leaving out the holds of whole machines where the listing shows them,
/// `holds_shown`; JSON output needs none.
pub(super) async fn rows(
    ctx: &Context,
    entries: &[MachineEntry],
    pooled: &[PooledEntry],
    holds_shown: bool,
) -> Result<Vec<String>> {
    if ctx.json || (entries.is_empty() && pooled.is_empty()) {
        return Ok(Vec::new());
    }
    let repositories = crate::client::repositories::list(&ctx.paths).await?;
    let numbers = space_numbers(ctx).await?;
    Ok(ui::queue_rows(
        entries,
        pooled,
        &repositories,
        &numbers,
        Palette::stdout(ctx.json),
        holds_shown,
    ))
}

/// The number of each space the caller sees on any machine, the hidden
/// task spaces of seed builds and waiting CI jobs included.
pub(super) async fn space_numbers(ctx: &Context) -> Result<ui::SpaceNumbers> {
    let everywhere =
        crate::client::spaces::everywhere(&ctx.paths, true, HiddenSpaces::Shown, Question::Read)
            .await?;
    Ok(numbers_anywhere(&everywhere))
}

pub(super) fn numbers_anywhere(everywhere: &Everywhere) -> ui::SpaceNumbers {
    let here = (everywhere.here.iter()).map(|space| (space.id.clone(), space.number));
    let listed = (everywhere.elsewhere.iter()).flat_map(|view| &view.directory.spaces);
    let elsewhere = listed.map(|listed| (listed.space.id.clone(), listed.space.number));
    here.chain(elsewhere).collect()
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
