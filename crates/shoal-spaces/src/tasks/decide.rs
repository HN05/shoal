use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;

use crate::model::SpaceTask;

pub(super) fn recording(repository_removing: bool) -> Result<()> {
    ensure!(!repository_removing, "the repository is being removed");
    Ok(())
}

#[derive(Debug, PartialEq, Eq)]
pub(super) enum Removal {
    Remove,
    Gone,
}

/// Refuses a space of no task, which only its own removal takes.
pub(super) fn removal(recorded: Option<Option<SpaceTask>>, id: &SpaceId) -> Result<Removal> {
    match recorded {
        Some(Some(_)) => Ok(Removal::Remove),
        None => Ok(Removal::Gone),
        Some(None) => bail!("space {id} is no task's, so a task's end leaves it"),
    }
}

/// A CI job's space that left the queue meanwhile is gone, and a claim for a
/// workspace took it already.
pub(super) fn taking(recorded: Option<Option<SpaceTask>>, id: &SpaceId) -> Result<()> {
    match recorded {
        Some(Some(SpaceTask::CiJob)) => Ok(()),
        None => bail!("space {id} is gone, as its job left the queue"),
        Some(_) => bail!("space {id} no longer waits as a CI job's"),
    }
}

pub(super) fn job_removal(recorded: Option<Option<SpaceTask>>) -> Removal {
    match recorded {
        Some(Some(SpaceTask::CiJob)) => Removal::Remove,
        _ => Removal::Gone,
    }
}

/// A seed build never outlives its daemon, while a waiting CI job's entry and a
/// running one's claim stay in the store.
pub(super) fn leftovers(
    spaces: Vec<(SpaceId, Option<SpaceTask>)>,
    queued: &HashSet<SpaceId>,
    claimed: &HashSet<SpaceId>,
) -> Vec<SpaceId> {
    (spaces.into_iter())
        .filter_map(|(id, task)| task.map(|_| id))
        .filter(|id| !queued.contains(id) && !claimed.contains(id))
        .collect()
}

#[cfg(test)]
mod tests;
