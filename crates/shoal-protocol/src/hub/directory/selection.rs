use shoal_ids::space_ids::SpaceId;

use super::{HubView, Listed, SpaceSummary};
use crate::{list_status::ListStatus, model::Space, space_names::SpaceSelector};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Offered {
    /// Those with a worktree.
    WithWorktree,
    /// Those with a worktree, or an agent that runs or sleeps.
    Occupied,
    Spaces,
    Resumable,
}

impl Offered {
    pub fn offers(self, space: &SpaceSummary) -> bool {
        match self {
            Self::Resumable => space.resumable.is_some(),
            _ if space.worktree.is_some() => true,
            Self::Spaces => true,
            Self::Occupied => space.agent_runs_or_sleeps(),
            Self::WithWorktree => false,
        }
    }
}

impl Offered {
    /// Whether a picker offers `space` of this machine; never a task space,
    /// and what can resume is for the daemon to say.
    pub fn offers_here(self, space: &Space) -> bool {
        match self {
            _ if space.worktree().is_some() => true,
            _ if space.task().is_some() => false,
            Self::Spaces | Self::Resumable => true,
            Self::Occupied => space.space_state.live(),
            Self::WithWorktree => false,
        }
    }
}

impl SpaceSummary {
    /// Whether its agent runs, or sleeps in a wrapper that keeps running
    /// while Shoal stopped the agent until something wakes it.
    pub fn agent_runs_or_sleeps(&self) -> bool {
        self.running.is_some() || self.status == ListStatus::Asleep
    }
}

impl HubView {
    /// The space `selector` selects: by its ID, or by a number only one
    /// other machine's space, or a space that waits in the hub's pool, has;
    /// else why none is, when several have it.
    pub fn selected(&self, selector: &SpaceSelector) -> Result<Option<&Listed>, String> {
        let mut found = (self.directory.tree_spaces())
            .filter(|remote| selector.selects(&remote.space.id, remote.space.number));
        match (found.next(), found.next()) {
            (Some(remote), None) => Ok(Some(remote)),
            (Some(_), Some(_)) => Err(format!(
                "several other machines have a space {selector}; name it by the ID shoal list --json shows"
            )),
            (None, _) => Ok(None),
        }
    }

    /// The IDs of the spaces `attach -` returns to: those with a
    /// worktree, and the others whose agent runs or sleeps, since one whose
    /// agent exited has no session left.
    pub fn attachable(&self) -> Vec<SpaceId> {
        (self.directory.spaces.iter())
            .filter(|listed| listed.space.worktree.is_some() || listed.space.agent_runs_or_sleeps())
            .map(|listed| listed.space.id.clone())
            .collect()
    }

    pub fn listed(&self, id: &SpaceId) -> Option<&Listed> {
        (self.directory.spaces.iter()).find(|listed| &listed.space.id == id)
    }

    pub fn machine_name<'a>(&'a self, listed: &'a Listed) -> &'a str {
        let machine = self.directory.machine(&listed.machine);
        machine.map_or(listed.machine.as_str(), |machine| machine.name.as_str())
    }
}

#[cfg(test)]
mod tests;
