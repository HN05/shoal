use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use super::{Forwarding, Target};
use crate::space_names::SpaceSelector;

/// Requests about the places a space's executions run in and those Shoal
/// created for it, a workspace's or a chat's.
#[derive(Debug, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "snake_case")]
pub enum PlaceMethod {
    /// Where the space's executions run and the places Shoal created for
    /// it, a workspace's or a chat's.
    SpacePlaces { space: SpaceSelector },
    /// Record a place Shoal created for the workspace, which it closes once
    /// the workspace is removed.
    RecordOwnedPlace {
        workspace: SpaceSelector,
        origin: crate::sessions::Origin,
    },
    /// The places Shoal created for every workspace.
    OwnedPlaces,
    /// Close `place`, a place Shoal created for `workspace`, while the
    /// daemon's record still names that workspace its owner. The workspace
    /// may already be removed, so the request names it by ID.
    CloseOwnedPlace {
        workspace: shoal_ids::space_ids::SpaceId,
        place: crate::sessions::Origin,
    },
    /// Whose `place` is, as the daemon knows it for the workspace or chat
    /// `space`.
    PlaceOwnership {
        space: SpaceSelector,
        place: crate::sessions::Origin,
    },
    /// Record that a watcher process closes a place with `workspace`, so the
    /// daemon starts another once that process is gone.
    WatchPlace {
        workspace: SpaceSelector,
        watch: crate::sessions::PlaceWatch,
    },
    /// Forget the watch of `place` on `server` of `host` that `watcher`
    /// recorded, which ended. The workspace may already be removed, so the
    /// request names it by ID.
    UnwatchPlace {
        workspace: shoal_ids::space_ids::SpaceId,
        host: crate::sessions::HostName,
        server: String,
        place: String,
        watcher: crate::processes::Identity,
    },
}

impl PlaceMethod {
    pub(super) fn reads_only(&self) -> bool {
        match self {
            Self::SpacePlaces { .. }
            | Self::RecordOwnedPlace { .. }
            | Self::OwnedPlaces
            | Self::CloseOwnedPlace { .. }
            | Self::PlaceOwnership { .. }
            | Self::WatchPlace { .. }
            | Self::UnwatchPlace { .. } => false,
        }
    }

    pub(super) fn repeatable(&self) -> bool {
        match self {
            Self::SpacePlaces { .. } | Self::OwnedPlaces | Self::PlaceOwnership { .. } => true,
            Self::RecordOwnedPlace { .. }
            | Self::CloseOwnedPlace { .. }
            | Self::WatchPlace { .. }
            | Self::UnwatchPlace { .. } => false,
        }
    }
}

impl PlaceMethod {
    /// The places and terminal hosts are the caller's machine's.
    pub fn forwarding(&self) -> Forwarding {
        match self {
            Self::SpacePlaces { .. }
            | Self::RecordOwnedPlace { .. }
            | Self::OwnedPlaces
            | Self::CloseOwnedPlace { .. }
            | Self::PlaceOwnership { .. }
            | Self::WatchPlace { .. }
            | Self::UnwatchPlace { .. } => Forwarding::Never,
        }
    }

    pub fn target(&self) -> Option<Target<'_>> {
        match self {
            Self::RecordOwnedPlace { workspace, .. } | Self::WatchPlace { workspace, .. } => {
                Some(Target::Space(workspace))
            }
            Self::SpacePlaces { space } | Self::PlaceOwnership { space, .. } => {
                Some(Target::Space(space))
            }
            Self::OwnedPlaces | Self::CloseOwnedPlace { .. } | Self::UnwatchPlace { .. } => None,
        }
    }
}
