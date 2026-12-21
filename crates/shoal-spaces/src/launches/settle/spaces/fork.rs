use shoal_protocol::launches::{Launch, SpaceChoice};
use shoal_protocol::space_names::SpaceSelector;

#[derive(Debug, PartialEq, Eq)]
pub(super) enum ForkSource {
    Named {
        space: SpaceSelector,
        keeps_parent: bool,
    },
    MadeIn {
        keeps_parent: bool,
    },
}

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
