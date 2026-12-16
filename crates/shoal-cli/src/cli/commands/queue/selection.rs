use anyhow::{Context as _, Result, ensure};
use shoal_protocol::model::{PooledEntry, QueueTarget};

use crate::{
    cli::{commands::queued_agents, context::Context, ui},
    client::queue,
    model::{MachineEntry, Queues},
    state::QueueState,
};
use shoal_protocol::space_names::SpaceName;

impl From<Waiting> for QueueTarget {
    /// The target of what a picker offered, kept as it was listed: a
    /// pooled start a machine claimed meanwhile is then refused rather
    /// than named again as that machine's entry.
    fn from(waiting: Waiting) -> Self {
        match waiting {
            Waiting::Entry(listed) => Self::Entry(listed),
            Waiting::Pooled(space) => Self::Pooled(space),
        }
    }
}

#[derive(Clone)]
pub(super) enum Waiting {
    Entry(Box<MachineEntry>),
    Pooled(PooledEntry),
}

impl Waiting {
    fn in_queues(queues: Queues) -> Vec<Self> {
        let entries = (queues.entries.into_iter())
            .filter(|listed| listed.entry.state == QueueState::Queued)
            .map(|listed| Self::Entry(Box::new(listed)));
        let pooled = queues.pooled.into_iter().map(Self::Pooled);
        entries.chain(pooled).collect()
    }

    fn entry(&self) -> Option<&MachineEntry> {
        match self {
            Self::Entry(listed) => Some(listed.as_ref()),
            Self::Pooled(_) => None,
        }
    }

    fn pooled(&self) -> Option<&PooledEntry> {
        match self {
            Self::Entry(_) => None,
            Self::Pooled(space) => Some(space),
        }
    }

    pub(super) fn name(&self) -> &SpaceName {
        match self {
            Self::Entry(listed) => &listed.entry.name,
            Self::Pooled(space) => &space.name,
        }
    }
}

pub(super) async fn waiting(ctx: &Context) -> Result<Vec<Waiting>> {
    Ok(Waiting::in_queues(queued_agents::everywhere(ctx).await?))
}

/// What `selector` names, as the daemon resolves it, else what the user
/// picks among the waiting work `offered` accepts.
pub(super) async fn target(
    ctx: &Context,
    selector: Option<String>,
    prompt: &str,
    offered: impl Fn(&Waiting) -> bool,
) -> Result<QueueTarget> {
    if let Some(selector) = selector {
        return queue::target(&ctx.paths, selector).await;
    }
    let mut waiting = waiting(ctx).await?;
    waiting.retain(offered);
    ensure!(!waiting.is_empty(), "no agents wait in the queue");
    ui::require_argument(ctx, "queue entry", "entry")?;
    Ok(pick(ctx, &waiting, prompt).await?.into())
}

pub(super) async fn pick(ctx: &Context, waiting: &[Waiting], prompt: &str) -> Result<Waiting> {
    let picked = ui::pick(ctx, prompt, picker_entries(ctx, waiting).await?)?;
    let index: usize = picked.parse().context("picker returned an invalid entry")?;
    waiting
        .get(index)
        .cloned()
        .context("picker returned an unknown entry")
}

async fn picker_entries(ctx: &Context, waiting: &[Waiting]) -> Result<ui::Entries> {
    let entries: Vec<MachineEntry> = waiting.iter().filter_map(Waiting::entry).cloned().collect();
    let pooled: Vec<PooledEntry> = waiting
        .iter()
        .filter_map(Waiting::pooled)
        .cloned()
        .collect();
    let mut entry_rows = queued_agents::rows(ctx, &entries, &pooled, false).await?;
    let pooled_rows = entry_rows.split_off(entries.len().min(entry_rows.len()));
    Ok(labelled(waiting, entry_rows, pooled_rows))
}

/// A picker entry for each of `waiting`, by its index, labelled with its
/// row in the listing: the next of `entry_rows` for an entry, else of
/// `pooled_rows`, each in the order `waiting` holds them.
fn labelled(waiting: &[Waiting], entry_rows: Vec<String>, pooled_rows: Vec<String>) -> ui::Entries {
    let (mut entry_rows, mut pooled_rows) = (entry_rows.into_iter(), pooled_rows.into_iter());
    (waiting.iter().enumerate())
        .map(|(index, waiting)| {
            let rows = match waiting {
                Waiting::Entry(_) => &mut entry_rows,
                Waiting::Pooled(_) => &mut pooled_rows,
            };
            let label = rows.next().unwrap_or_default();
            (index.to_string(), label)
        })
        .collect()
}

#[cfg(test)]
mod tests;
