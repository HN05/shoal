//! The entry or pooled start a `shoal queue` command acts on, named or
//! picked.
use anyhow::{Context as _, Result, bail, ensure};
use shoal_ids::member_ids::MemberId;
use shoal_protocol::model::PooledEntry;
use shoal_selectors::Selector;

use crate::{
    cli::{commands::queued_agents, context::Context, ui},
    model::{MachineEntry, Queues},
    state::{QueueKind, QueueState},
};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};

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

/// What `shoal queue cancel` acts on: a queue's entry, or a start that
/// waits in the hub's pool.
pub(super) enum Target {
    Entry(Box<Selected>),
    Pooled(PooledEntry),
}

impl From<Waiting> for Target {
    /// The target of what a picker offered, kept as it was listed: a
    /// pooled start a machine claimed meanwhile is then refused rather
    /// than named again as that machine's entry.
    fn from(waiting: Waiting) -> Self {
        match waiting {
            Waiting::Entry(listed) => Self::Entry(Box::new(Selected::of(&listed))),
            Waiting::Pooled(space) => Self::Pooled(space),
        }
    }
}

/// What waits to start, as the queue's pickers offer it.
#[derive(Clone)]
pub(super) enum Waiting {
    Entry(Box<MachineEntry>),
    Pooled(PooledEntry),
}

impl Waiting {
    /// The waiting entries of `queues`, then the starts in the hub's pool.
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

    /// The ID that names it to the daemon.
    pub(super) fn selector(&self) -> String {
        match self {
            Self::Entry(listed) => listed.entry.id.to_string(),
            Self::Pooled(space) => space.id.to_string(),
        }
    }
}

/// What waits in every joined machine's queue and in the hub's pool.
pub(super) async fn waiting(ctx: &Context) -> Result<Vec<Waiting>> {
    Ok(Waiting::in_queues(queued_agents::everywhere(ctx).await?))
}

/// The pooled start or entry `selector` names, else the one picked among
/// all that wait.
pub(super) async fn target(
    ctx: &Context,
    selector: Option<String>,
    prompt: &str,
) -> Result<Target> {
    if let Some(selector) = selector {
        return named_target(ctx, selector).await;
    }
    let waiting = waiting(ctx).await?;
    ensure!(!waiting.is_empty(), "no agents wait in the queue");
    ui::require_argument(ctx, "queue entry", "entry")?;
    Ok(pick(ctx, &waiting, prompt).await?.into())
}

/// The start in the hub's pool whose space `selector` names, if any.
pub(super) async fn named_pooled(
    ctx: &Context,
    selector: Option<&str>,
) -> Result<Option<PooledEntry>> {
    let Some(selector) = selector else {
        return Ok(None);
    };
    let queues = queued_agents::everywhere(ctx).await?;
    Ok(queues.find_pooled(selector).cloned())
}

/// The start in the hub's pool whose space `selector` names, else the
/// entry it names.
async fn named_target(ctx: &Context, selector: String) -> Result<Target> {
    let queues = queued_agents::everywhere(ctx).await?;
    if let Some(space) = queues.find_pooled(&selector) {
        return Ok(Target::Pooled(space.clone()));
    }
    let selected = named_in(ctx, &queues, selector).await?;
    Ok(Target::Entry(Box::new(selected)))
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
    waiting.retain(|waiting| waiting.entry().is_some_and(&offered));
    ensure!(!waiting.is_empty(), "no agents wait in the queue");
    ui::require_argument(ctx, "queue entry", "entry")?;
    let picked = pick(ctx, &waiting, prompt).await?;
    let listed = picked.entry().context("picker returned a pooled start")?;
    Ok(Selected::of(listed))
}

/// The entry `selector` names on any machine: an entry by its ID, else a
/// space by its number or ID, for its entry, as the listing's rows and the
/// notices of a stopped agent name it. Anything else is left for the daemon
/// to refuse.
async fn named(ctx: &Context, selector: String) -> Result<Selected> {
    let queues = queued_agents::everywhere(ctx).await?;
    named_in(ctx, &queues, selector).await
}

/// [`named`] among `queues`.
async fn named_in(ctx: &Context, queues: &Queues, selector: String) -> Result<Selected> {
    if let Some(listed) = queues.find(&selector) {
        return Ok(Selected::of(listed));
    }
    let Ok(space) = SpaceSelector::parse(&selector) else {
        return Ok(Selected::unlisted(selector));
    };
    let numbers = queued_agents::space_numbers(ctx).await?;
    match space_entry(queues, &numbers, &space)? {
        Some(listed) => Ok(Selected::of(listed)),
        None => Ok(Selected::unlisted(selector)),
    }
}

/// The entry, of any machine's queue, of the space among `numbers` that
/// `selector` names: its agent's launch or restore, else its only entry.
/// Several entries without an agent's, such as commands, are ambiguous.
fn space_entry<'a>(
    queues: &'a Queues,
    numbers: &ui::SpaceNumbers,
    selector: &SpaceSelector,
) -> Result<Option<&'a MachineEntry>> {
    let Some((space, number)) =
        (numbers.iter()).find(|(id, number)| selector.selects(id, **number))
    else {
        return Ok(None);
    };
    let entries: Vec<&MachineEntry> = (queues.entries.iter())
        .filter(|listed| listed.entry.space() == Some(space))
        .collect();
    let agent = (entries.iter())
        .find(|listed| matches!(listed.entry.kind, QueueKind::Launch | QueueKind::Restore));
    match (agent, entries.as_slice()) {
        (Some(agent), _) => Ok(Some(agent)),
        (None, []) => Ok(None),
        (None, [only]) => Ok(Some(only)),
        (None, _) => {
            bail!(
                "space {number} has several entries in the agent queue; shoal queue picks one",
                number = Selector::from(number)
            )
        }
    }
}

pub(super) async fn pick(ctx: &Context, waiting: &[Waiting], prompt: &str) -> Result<Waiting> {
    let picked = ui::pick(ctx, prompt, picker_entries(ctx, waiting).await?)?;
    let index: usize = picked.parse().context("picker returned an invalid entry")?;
    waiting
        .get(index)
        .cloned()
        .context("picker returned an unknown entry")
}

/// The picker's entries for `waiting`, each labelled with its row in the
/// queue's listing.
async fn picker_entries(ctx: &Context, waiting: &[Waiting]) -> Result<ui::Entries> {
    let entries: Vec<MachineEntry> = waiting.iter().filter_map(Waiting::entry).cloned().collect();
    let pooled: Vec<PooledEntry> = waiting
        .iter()
        .filter_map(Waiting::pooled)
        .cloned()
        .collect();
    let mut entry_rows = queued_agents::rows(ctx, &entries, &pooled).await?;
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
