use anyhow::Result;
use shoal_protocol::model::Queues;

use crate::cli::{
    args::sessions::QueueArgs,
    commands::{listing::ListFilter, queued_agents},
    context::CommandContext,
    ui,
};

pub(super) async fn list(
    ctx: &CommandContext<QueueArgs>,
    repository: Option<String>,
    selector: Option<shoal_protocol::hub::MachineSelector>,
) -> Result<i32> {
    let filter = ListFilter::resolve(ctx, repository, Vec::new()).await?;
    let machine = super::super::listing_machine::select(ctx, selector).await?;
    let mut queues = queued_agents::listed(ctx, &filter, machine.as_ref()).await?;
    ui::group_queue(&mut queues);
    let rows = queued_agents::rows(ctx, &queues.entries, &queues.pooled, true).await?;
    let lines = ui::queue_lines(&queues, rows);
    let machines = machine_lines(ctx, &queues).await?;
    ctx.show_listing(machine.as_ref(), queues, |queues| {
        for line in machines {
            outln!("{line}");
        }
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

/// What holds each machine's memory in `queues`, which JSON output needs
/// no lines for.
async fn machine_lines(ctx: &CommandContext<QueueArgs>, queues: &Queues) -> Result<Vec<String>> {
    if ctx.json {
        return Ok(Vec::new());
    }
    let numbers = queued_agents::space_numbers(ctx).await?;
    let palette = crate::cli::output::Palette::stdout(ctx.json);
    let now = shoal_protocol::time::UnixTime::now();
    Ok(ui::machine_load_lines(queues, &numbers, (now, palette)))
}
