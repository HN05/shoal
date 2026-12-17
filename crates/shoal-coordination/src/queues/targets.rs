use anyhow::{Context as _, Result, bail};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

use super::with_others;
use crate::{
    Coordination,
    daemon::Daemon,
    model::{Located, MachineEntry, QueueTarget, Queues},
    refusal::Refusal,
    scope::Caller,
    state::QueueKind,
};

impl Coordination {
    /// What `selector` names among the waiting work `caller` reaches on
    /// every joined machine: a start in the hub's pool by its space, an
    /// entry by its ID, else the entry of the space it names. Another
    /// machine's entries are those it lists, and it checks the caller's
    /// scope again when the caller acts on one.
    pub async fn queue_target(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &str,
    ) -> Result<QueueTarget> {
        let here = self.reachable_queue(daemon, caller).await?;
        let queues = with_others(daemon, caller, here).await;
        if let Some(target) = listed_target(&queues, selector) {
            return Ok(target);
        }
        let not_queued = || format!("{selector} is not in the agent queue");
        let space = named_space(daemon, selector)
            .await?
            .with_context(not_queued)?;
        let entry = space_entry(&queues, space.id(), space.number())?;
        let entry = entry.with_context(not_queued)?;
        Ok(QueueTarget::Entry(Box::new(entry.clone())))
    }
}

/// The start in the hub's pool whose space `selector` names, else the entry
/// with the ID `selector`.
fn listed_target(queues: &Queues, selector: &str) -> Option<QueueTarget> {
    if let Some(space) = queues.find_pooled(selector) {
        return Some(QueueTarget::Pooled(space.clone()));
    }
    let entry = queues.find(selector)?;
    Some(QueueTarget::Entry(Box::new(entry.clone())))
}

/// The space `selector` names on any joined machine, a task's included,
/// none for a selector that names no space.
async fn named_space(daemon: &dyn Daemon, selector: &str) -> Result<Option<Located>> {
    let Ok(space) = SpaceSelector::parse(selector) else {
        return Ok(None);
    };
    match daemon.spaces().space_with_task_anywhere(&space).await {
        Ok(located) => Ok(Some(located)),
        Err(error) if Refusal::absent_space(&error).is_some() => Ok(None),
        Err(error) => Err(error),
    }
}

/// The entry of the space `space`, numbered `number`, among `queues`: its
/// agent's launch or restore, else its only entry. Several entries without
/// an agent's, such as commands, are ambiguous.
fn space_entry<'a>(
    queues: &'a Queues,
    space: &SpaceId,
    number: SpaceNumber,
) -> Result<Option<&'a MachineEntry>> {
    let entries: Vec<&MachineEntry> = (queues.entries.iter())
        .filter(|listed| listed.entry.space() == Some(space))
        .collect();
    let agent = (entries.iter())
        .find(|listed| matches!(listed.entry.kind, QueueKind::Launch | QueueKind::Restore));
    match (agent, entries.as_slice()) {
        (Some(agent), _) => Ok(Some(agent)),
        (None, []) => Ok(None),
        (None, [only]) => Ok(Some(only)),
        (None, _) => bail!(
            "space {} has several entries in the agent queue; shoal queue picks one",
            Selector::from(number)
        ),
    }
}

#[cfg(test)]
mod tests;
