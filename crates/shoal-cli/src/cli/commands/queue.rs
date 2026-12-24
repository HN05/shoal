mod attach;
mod changes;
mod following;
mod listing;
mod menu;
mod selection;

use anyhow::Result;

use crate::cli::{
    args::sessions::{QueueArgs, QueueCancelArgs, QueueCommand, QueueStartArgs},
    context::Context,
    leaf::{Effect, LeafCommand},
};
use crate::client::output::queue::{Cancelled, Queue, Started};

/// Its picker starts or cancels the entry picked, which prints that entry.
impl LeafCommand for QueueArgs {
    const PATH: &'static [&'static str] = &["queue"];
    const EFFECT: Effect = Effect::Read;
    type Output = Queue;
}

impl LeafCommand for QueueStartArgs {
    const PATH: &'static [&'static str] = &["queue", "start"];
    const EFFECT: Effect = Effect::Action;
    type Output = Started;
}

impl LeafCommand for QueueCancelArgs {
    const PATH: &'static [&'static str] = &["queue", "cancel"];
    const EFFECT: Effect = Effect::Action;
    type Output = Cancelled;
}

pub(super) async fn run(ctx: Context, args: QueueArgs) -> Result<i32> {
    match args.command {
        Some(QueueCommand::Start(start)) => {
            let starting = changes::Starting {
                attach: start.attach,
                machine: start.machine.clone(),
            };
            changes::start(&ctx.typed(&start), start.entry, starting).await
        }
        Some(QueueCommand::Cancel(cancel)) => {
            changes::cancel(&ctx.typed(&cancel), cancel.entry).await
        }
        None => {
            let ctx = ctx.typed(&args);
            match args.machine.is_none()
                && args.repository.is_none()
                && !args.print
                && ctx.interactive_output()
            {
                true => menu::choose(&ctx).await,
                false => listing::list(&ctx, args.repository, args.machine).await,
            }
        }
    }
}
