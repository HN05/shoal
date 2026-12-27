use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_selectors::Path;

use super::{Forwarding, Target};
use crate::space_names::SpaceSelector;
use crate::watches::WatchedChanges;

/// Requests about saved watches: those of the space `space`, or without
/// one, those of the caller's space, which for the user is space 0.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum WatchMethod {
    /// Save a watch of each of `paths`, which starts silently. One that is
    /// saved already tells of `on` from now. Answers with
    /// [`super::Body::SavedWatches`].
    SaveWatches {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        paths: Vec<Path>,
        #[serde(default)]
        on: WatchedChanges,
    },
    /// End the watches of `paths`, with what waits to be told of them.
    /// Answers with those it ended as [`super::Body::SavedWatches`].
    EndWatches {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
        paths: Vec<Path>,
    },
    /// The saved watches, active and suspended. Without `space`, the user's
    /// list holds those of every space of this machine. Answers with
    /// [`super::Body::SavedWatches`].
    ListWatches {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        space: Option<SpaceSelector>,
    },
}

impl WatchMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::ListWatches { .. } => true,
            Self::SaveWatches { .. } | Self::EndWatches { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            // A watch saved again stays one watch.
            Self::ListWatches { .. } | Self::SaveWatches { .. } => true,
            Self::EndWatches { .. } => false,
        }
    }

    pub fn space(&self) -> Option<&SpaceSelector> {
        match self {
            Self::SaveWatches { space, .. }
            | Self::EndWatches { space, .. }
            | Self::ListWatches { space } => space.as_ref(),
        }
    }

    pub fn space_mut(&mut self) -> &mut Option<SpaceSelector> {
        match self {
            Self::SaveWatches { space, .. }
            | Self::EndWatches { space, .. }
            | Self::ListWatches { space } => space,
        }
    }

    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SaveWatches { .. } | Self::EndWatches { .. } | Self::ListWatches { .. } => {
                Forwarding::Online
            }
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        self.space().map(Target::Space)
    }
}
