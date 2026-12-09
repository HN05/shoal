//! `shoal queue` on a terminal: pick a waiting entry or pooled start, then
//! what to do with it.
use anyhow::Result;

use super::{
    changes, listing,
    selection::{self, Waiting},
};
use crate::cli::{args::sessions::QueueArgs, context::CommandContext, ui};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Start,
    StartAttached,
    Cancel,
}

/// Pick a waiting entry or pooled start, then an action; with nothing
/// waiting, list the queue.
pub(super) async fn choose(ctx: &CommandContext<QueueArgs>) -> Result<i32> {
    let waiting = selection::waiting(ctx).await?;
    if waiting.is_empty() {
        return listing::list(ctx, None).await;
    }
    let picked = selection::pick(ctx, &waiting, "Queue> ").await?;
    let skip_queue = crate::config::permissions::PermissionKey::SkipQueue;
    let may_start = crate::cli::commands::authorization::permits(ctx, skip_queue).await?;
    let actions = actions(&picked, may_start);
    let action = ui::pick_choice(ctx, &format!("{}> ", picked.name()), &actions)?;
    match action {
        Action::Start => {
            let starting = changes::Starting::default();
            changes::start(ctx, Some(picked.selector()), starting).await
        }
        Action::StartAttached => {
            let starting = changes::Starting {
                attach: true,
                ..changes::Starting::default()
            };
            changes::start(ctx, Some(picked.selector()), starting).await
        }
        Action::Cancel => changes::cancel_target(ctx, picked.into()).await,
    }
}

/// What the picker offers for `waiting`: an entry or pooled start starts
/// only where the `skip_queue` permission lets, which `may_start` says, and
/// only an entry of a machine's queue starts attached.
fn actions(waiting: &Waiting, may_start: bool) -> Vec<(Action, &'static str)> {
    let cancel = (Action::Cancel, "Cancel");
    if !may_start {
        return vec![cancel];
    }
    let mut actions = vec![(Action::Start, "Start now")];
    if let Waiting::Entry(listed) = waiting
        && super::attach::offered(listed)
    {
        actions.push((Action::StartAttached, "Start and attach"));
    }
    actions.push(cancel);
    actions
}

#[cfg(test)]
mod tests;
