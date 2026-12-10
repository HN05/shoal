use crate::cli::args::threads::{ThreadAddArgs, ThreadRemoveArgs, ThreadSwitchArgs};
use crate::cli::{
    context::CommandContext,
    leaf::{Effect, LeafCommand},
};
use anyhow::Result;
use shoal_protocol::{
    edits::EditNumber,
    space_names::SpaceSelector,
    threads::{Thread, ThreadNumber, ThreadState},
};

use crate::{
    cli::{
        commands::edits,
        context::Context,
        ui::{self, Fallback},
    },
    client::threads,
};

pub(in crate::cli::commands) enum Switch {
    To(Option<ThreadNumber>),
    Show,
}

impl LeafCommand for ThreadSwitchArgs {
    const PATH: &'static [&'static str] = &["thread", "switch"];
    const EFFECT: Effect = Effect::Action;
    type Output = Option<Thread>;
}

impl LeafCommand for ThreadAddArgs {
    const PATH: &'static [&'static str] = &["thread", "add"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<shoal_protocol::edits::Edit>;
}

impl LeafCommand for ThreadRemoveArgs {
    const PATH: &'static [&'static str] = &["thread", "remove"];
    const EFFECT: Effect = Effect::Action;
    type Output = Vec<shoal_protocol::edits::Edit>;
}

pub(in crate::cli::commands) async fn switch(
    ctx: &CommandContext<ThreadSwitchArgs>,
    switch: Switch,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let space = ui::select_space(ctx, space, Fallback::OwnSpace).await?;
    let to = match switch {
        Switch::To(thread) => Some(thread),
        Switch::Show => picked(ctx, &space).await?.map(Some),
    };
    let Some(to) = to else {
        let current = threads::current(&ctx.paths, space).await?;
        ctx.emit(
            &format!("Your edits are for {}.", described(current.as_ref())),
            current,
        )?;
        return Ok(0);
    };
    let switched = threads::switch(&ctx.paths, space, to).await?;
    let message = format!(
        "Your edits from now on are for {}.",
        described(switched.as_ref())
    );
    ctx.emit(&message, switched)?;
    Ok(0)
}

/// An open thread of `space` picked on a terminal; none elsewhere, or
/// without one to pick.
async fn picked(ctx: &Context, space: &SpaceSelector) -> Result<Option<ThreadNumber>> {
    if !ctx.interactive_output() {
        return Ok(None);
    }
    let listing = threads::list(&ctx.paths, Some(space.clone()), ThreadState::Open).await?;
    if listing.threads.is_empty() {
        return Ok(None);
    }
    let thread = super::listing::pick(ctx, listing.threads)?;
    Ok(Some(ThreadNumber::Full(thread.number)))
}

fn described(thread: Option<&Thread>) -> String {
    match thread {
        Some(thread) => format!("thread {}: {}", thread.number.thread(), thread.one_line()),
        None => "no thread".into(),
    }
}

pub(in crate::cli::commands) async fn add(
    ctx: &CommandContext<ThreadAddArgs>,
    thread: ThreadNumber,
    numbers: Vec<EditNumber>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let space = edits::own_space(ctx, space, &numbers).await?;
    let added = threads::add_edits(&ctx.paths, thread, space, numbers).await?;
    let message = format!("Put {} into thread {thread}.", edits::labels(&added));
    ctx.emit(&message, added)?;
    Ok(0)
}

pub(in crate::cli::commands) async fn remove(
    ctx: &CommandContext<ThreadRemoveArgs>,
    thread: ThreadNumber,
    numbers: Vec<EditNumber>,
    space: Option<SpaceSelector>,
) -> Result<i32> {
    let space = edits::own_space(ctx, space, &numbers).await?;
    let removed = threads::remove_edits(&ctx.paths, thread, space, numbers).await?;
    let message = format!("Took {} out of thread {thread}.", edits::labels(&removed));
    ctx.emit(&message, removed)?;
    Ok(0)
}
