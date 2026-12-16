//! The decisions over task spaces: pure functions over what their
//! transactions read.
use std::collections::HashSet;

use anyhow::{Result, bail, ensure};
use shoal_ids::space_ids::SpaceId;

use crate::model::SpaceTask;

/// Refuses a task space in a repository being removed, which takes no new
/// space.
pub(super) fn recording(repository_removing: bool) -> Result<()> {
    ensure!(!repository_removing, "the repository is being removed");
    Ok(())
}

/// What removing a task's space does.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum Removal {
    Remove,
    /// It is gone already, as after a restart's sweep.
    Gone,
}

/// What removing the space `id` does, given its `recorded` task: none for
/// a space that is gone. Refuses a space of no task, which only its own
/// removal takes.
pub(super) fn removal(recorded: Option<Option<SpaceTask>>, id: &SpaceId) -> Result<Removal> {
    match recorded {
        Some(Some(_)) => Ok(Removal::Remove),
        None => Ok(Removal::Gone),
        Some(None) => bail!("space {id} is no task's, so a task's end leaves it"),
    }
}

/// Refuses to take the space `id`, whose task is `recorded`, for a job's
/// claim unless it still waits as a CI job's: one that left the queue
/// meanwhile is gone, and a claim for a workspace took it already.
pub(super) fn taking(recorded: Option<Option<SpaceTask>>, id: &SpaceId) -> Result<()> {
    match recorded {
        Some(Some(SpaceTask::CiJob)) => Ok(()),
        None => bail!("space {id} is gone, as its job left the queue"),
        Some(_) => bail!("space {id} no longer waits as a CI job's"),
    }
}

/// What removing the space of a CI job that left the queue unclaimed does,
/// given its `recorded` task: none for a space that is gone, or that a
/// claim took for the job's workspace, which its job's end removes.
pub(super) fn job_removal(recorded: Option<Option<SpaceTask>>) -> Removal {
    match recorded {
        Some(Some(SpaceTask::CiJob)) => Removal::Remove,
        _ => Removal::Gone,
    }
}

/// The spaces among `spaces` that tasks of an earlier daemon left: every
/// one with a task but those among `queued`, which a queue entry still
/// names, and those among `claimed`, which a claimed CI job runs in. A
/// seed build never outlives its daemon, while a waiting CI job's entry
/// and a running one's claim stay in the store.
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
