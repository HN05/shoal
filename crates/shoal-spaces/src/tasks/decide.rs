//! The decisions over task spaces: pure functions over what their
//! transactions read.
use anyhow::{Result, bail, ensure};
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::space_names::SpaceName;

use crate::model::SpaceTask;

/// The name of the space recorded for `task`, unless its repository is
/// being removed, which takes no new space.
pub(super) fn recording(task: SpaceTask, repository_removing: bool) -> Result<SpaceName> {
    ensure!(!repository_removing, "the repository is being removed");
    Ok(SpaceName::derive(task.label(), task.label()))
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

/// The spaces among `spaces` that tasks of an earlier daemon left: every
/// one with a task, since no task outlives its daemon.
pub(super) fn leftovers(spaces: Vec<(SpaceId, Option<SpaceTask>)>) -> Vec<SpaceId> {
    (spaces.into_iter())
        .filter_map(|(id, task)| task.map(|_| id))
        .collect()
}

/// Why a request for a workspace or a chat refuses the space `number`,
/// which `task` holds.
pub fn refusal(number: SpaceNumber, task: SpaceTask) -> anyhow::Error {
    anyhow::anyhow!(
        "space {number} is a {}'s task space, which only shoal status, shoal log and shoal queue act on",
        task.label()
    )
}

#[cfg(test)]
mod tests;
