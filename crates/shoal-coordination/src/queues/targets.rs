use anyhow::{Result, bail};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::space_names::SpaceSelector;
use shoal_selectors::Selector;

use super::with_others;
use crate::{
    Coordination,
    daemon::Daemon,
    model::{Located, MachineEntry, QueueTarget, Queues},
    refusal::{Reason, Refusal},
    scope::Caller,
    state::QueueKind,
};

impl Coordination {
    /// Another machine checks the caller's scope again when the caller acts
    /// on one of its entries.
    pub async fn queue_target(
        &self,
        daemon: &dyn Daemon,
        caller: &Caller,
        selector: &str,
    ) -> Result<QueueTarget> {
        let here = self.reachable_queue(daemon, caller).await?;
        let queues = with_others(daemon, caller, here).await;
        if let Some(target) = listed_target(&queues, selector)? {
            return Ok(target);
        }
        let not_queued = || {
            let message = format!("{selector} is not in the agent queue");
            anyhow::Error::from(Refusal::new(Reason::NotFound, message))
        };
        let space = named_space(daemon, selector)
            .await?
            .ok_or_else(not_queued)?;
        let entry = space_entry(&queues, space.id(), space.number())?;
        let entry = entry.ok_or_else(not_queued)?;
        Ok(QueueTarget::Entry(Box::new(entry.clone())))
    }
}

fn listed_target(queues: &Queues, selector: &str) -> Result<Option<QueueTarget>> {
    if let Some(space) = queues.find_pooled(selector) {
        return Ok(Some(QueueTarget::Pooled(space.clone())));
    }
    let mut matches = queues
        .entries
        .iter()
        .filter(|listed| listed.entry.id == selector);
    let entry = matches.next();
    if matches.next().is_some() {
        bail!("queue entry ID {selector} is ambiguous; shoal queue picks one");
    }
    Ok(entry.map(|entry| QueueTarget::Entry(Box::new(entry.clone()))))
}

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
