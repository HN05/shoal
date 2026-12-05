//! Whether a command runs in the user's own terminal or in a process that
//! inherits a space's scope, as the process reads it from its environment.
use std::path::Path;

use crate::model::{Space, Spaces};
use shoal_ids::space_ids::SpaceId;

/// Whether a command runs unscoped, in the user's own terminal, or scoped,
/// in a process that inherits a space's scope.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Scoping {
    Unscoped,
    Scoped,
}

impl Scoping {
    /// Scoped when this process, `scoped` when its requests carry a space's
    /// scope, or an ancestor carries scope for the `state` directory, so a
    /// cleared scope token does not unscope it.
    pub fn inherited(state: &Path, scoped: bool) -> Self {
        Self::when(crate::process::scoped::inherits_scope(state, scoped))
    }

    /// Scoped when the process that inherited `env`, `scoped` when its
    /// requests carry a space's scope, carries a scope that names its own
    /// workspace; a chat's scope names none.
    pub fn of_workspace(env: &crate::env::Environment, scoped: bool) -> Self {
        Self::when(crate::env::workspace_scope(env, scoped))
    }

    /// The spaces among `spaces`, those this process sees, that it acts on
    /// together: every one unscoped, and scoped those its scope reaches but
    /// its own, the space of the process that inherited `env`. A space its
    /// own reads is seen for that alone, unless it is below its own.
    pub fn reached_below(self, spaces: Spaces, env: &crate::env::Environment) -> Vec<Space> {
        if self == Self::Unscoped {
            return spaces.0;
        }
        let own = crate::env::own_space(env);
        let read: Vec<SpaceId> = (spaces.iter())
            .find(|space| own.as_ref() == Some(&space.id))
            .map(|space| space.reads.iter().map(|read| read.id.clone()).collect())
            .unwrap_or_default();
        let below: Vec<SpaceId> = (own.as_ref().map(|own| spaces.below(own)).into_iter())
            .flatten()
            .map(|space| space.id)
            .collect();
        let only_read = |id: &SpaceId| read.contains(id) && !below.contains(id);
        (spaces.0.into_iter())
            .filter(|space| Some(&space.id) != own.as_ref() && !only_read(&space.id))
            .collect()
    }

    fn when(scoped: bool) -> Self {
        match scoped {
            true => Self::Scoped,
            false => Self::Unscoped,
        }
    }
}

#[cfg(test)]
mod tests;
