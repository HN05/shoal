//! The entry a `shoal queue` command acts on, named or picked.
use anyhow::{Context as _, Result, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};

use crate::{
    cli::{commands::queued_agents, context::Context, ui},
    model::{Everywhere, MachineEntry, Queues},
    state::{QueueKind, QueueState},
};
use shoal_protocol::space_names::SpaceSelector;

/// The entry a command acts on: its ID, with the other machine whose
/// queue holds it, if any.
pub(super) struct Selected {
    pub(super) id: String,
    pub(super) machine: Option<MemberId>,
    /// Its listing, unless the daemon is left to refuse what it names.
    pub(super) listed: Option<MachineEntry>,
}

impl Selected {
    fn of(listed: &MachineEntry) -> Self {
        Self {
            id: listed.entry.id.to_string(),
            machine: listed.elsewhere().map(|machine| machine.id.clone()),
            listed: Some(listed.clone()),
        }
    }

    /// `selector`, which names no listed entry, as this machine's daemon
    /// reads it.
    fn unlisted(selector: String) -> Self {
        Self {
            id: selector,
            machine: None,
            listed: None,
        }
    }
}

/// The waiting entries of every joined machine's queue.
pub(super) async fn waiting(ctx: &Context) -> Result<Vec<MachineEntry>> {
    let mut entries = queued_agents::everywhere(ctx).await?.entries;
    entries.retain(|listed| listed.entry.state == QueueState::Queued);
    Ok(entries)
}

pub(super) async fn selected(
    ctx: &Context,
    selector: Option<String>,
    prompt: &str,
) -> Result<Selected> {
    selected_among(ctx, selector, prompt, |_| true).await
}

pub(super) async fn selected_among(
    ctx: &Context,
    selector: Option<String>,
    prompt: &str,
    offered: impl Fn(&MachineEntry) -> bool,
) -> Result<Selected> {
    if let Some(selector) = selector {
        return named(ctx, selector).await;
    }
    let mut waiting = waiting(ctx).await?;
    waiting.retain(|listed| offered(listed));
    ensure!(!waiting.is_empty(), "no agents wait in the queue");
    ui::require_argument(ctx, "queue entry", "entry")?;
    Ok(Selected::of(&pick_entry(ctx, &waiting, prompt).await?))
}

/// The entry `selector` names on any machine: an entry by its ID, else a
/// space by its number or ID, for its queued restore, as the notices of a
/// stopped agent name it. Anything else is left for the daemon to refuse.
async fn named(ctx: &Context, selector: String) -> Result<Selected> {
    let queues = queued_agents::everywhere(ctx).await?;
    if let Some(listed) = queues.find(&selector) {
        return Ok(Selected::of(listed));
    }
    let Ok(space) = SpaceSelector::parse(&selector) else {
        return Ok(Selected::unlisted(selector));
    };
    let everywhere = crate::client::spaces::everywhere(&ctx.paths, true).await?;
    match restore_named(&queues, &spaces_anywhere(&everywhere), &space) {
        Some(listed) => Ok(Selected::of(listed)),
        None => Ok(Selected::unlisted(selector)),
    }
}

/// Each space the caller sees on any machine, by its ID and number.
fn spaces_anywhere(everywhere: &Everywhere) -> Vec<(SpaceId, SpaceNumber)> {
    let here = (everywhere.here.iter()).map(|space| (space.id.clone(), space.number));
    let listed = (everywhere.elsewhere.iter()).flat_map(|view| &view.directory.spaces);
    let elsewhere = listed.map(|listed| (listed.space.id.clone(), listed.space.number));
    here.chain(elsewhere).collect()
}

/// The queued restore, of any machine's queue, of the space among `spaces`
/// that `selector` names.
fn restore_named<'a>(
    queues: &'a Queues,
    spaces: &[(SpaceId, SpaceNumber)],
    selector: &SpaceSelector,
) -> Option<&'a MachineEntry> {
    let (id, _) = (spaces.iter()).find(|(id, number)| selector.selects(id, *number))?;
    (queues.entries.iter())
        .find(|listed| listed.entry.kind == QueueKind::Restore && listed.entry.space() == Some(id))
}

pub(super) async fn pick_entry(
    ctx: &Context,
    entries: &[MachineEntry],
    prompt: &str,
) -> Result<MachineEntry> {
    let id = ui::pick(ctx, prompt, labelled(ctx, entries).await?)?;
    entries
        .iter()
        .find(|listed| listed.entry.id == id)
        .cloned()
        .context("picker returned an unknown entry")
}

async fn labelled(ctx: &Context, entries: &[MachineEntry]) -> Result<ui::Entries> {
    let rows = queued_agents::rows(ctx, entries).await?;
    Ok(entries
        .iter()
        .map(|listed| listed.entry.id.to_string())
        .zip(rows)
        .collect())
}

#[cfg(test)]
mod tests;
