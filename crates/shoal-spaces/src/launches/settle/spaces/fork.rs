//! The space whose agent's session a fork starts from, and whether the
//! fork goes below it.
use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

/// Where the session a fork starts from comes from.
#[derive(Debug, PartialEq, Eq)]
pub(super) enum ForkSource {
    Named {
        space: SpaceSelector,
        keeps_parent: bool,
    },
    /// The space the start was made in.
    MadeIn { keeps_parent: bool },
}

/// The space whose agent's session a fork starts from: the one `choice`
/// names, else the one the start copies, else the one it was made in for a
/// start in an existing workspace, else the one it goes below. A start that
/// copies or goes into an existing workspace keeps its parent; another goes
/// below the space it forks.
pub(super) fn fork_source(launch: &Launch, choice: SpaceChoice) -> ForkSource {
    let keeps_parent = launch.copy.is_some() || launch.in_workspace.is_some();
    let named = |space: &SpaceSelector| ForkSource::Named {
        space: space.clone(),
        keeps_parent,
    };
    if let SpaceChoice::Space(space) = &choice {
        return named(space);
    }
    match (&launch.copy, &launch.in_workspace, &launch.parent) {
        (Some(SpaceChoice::Space(copied)), _, _) => named(copied),
        (Some(SpaceChoice::Current), _, _) | (None, Some(_), _) | (None, None, None) => {
            ForkSource::MadeIn { keeps_parent }
        }
        (None, None, Some(parent)) => named(parent),
    }
}

#[cfg(test)]
mod tests;
