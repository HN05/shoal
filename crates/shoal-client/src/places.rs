use shoal_ids::space_ids::SpaceId;

use anyhow::Result;

use crate::connection::{Daemon, call, request};
use shoal_protocol::{
    model::{OwnedPlace, SpacePlaces},
    protocol::PlaceMethod,
    sessions::{Origin, PlaceClose, PlaceOwnership, PlaceWatch},
    space_names::SpaceSelector,
};

pub async fn owned_places(daemon: &impl Daemon) -> Result<Vec<OwnedPlace>> {
    request(daemon, PlaceMethod::OwnedPlaces).await
}

pub async fn places(daemon: &impl Daemon, space: SpaceSelector) -> Result<SpacePlaces> {
    request(daemon, PlaceMethod::SpacePlaces { space }).await
}

/// Record `origin`, a place Shoal created for `workspace`, so the daemon
/// closes it once the workspace is removed.
pub async fn record_owned_place(
    daemon: &impl Daemon,
    workspace: &SpaceId,
    origin: Origin,
) -> Result<()> {
    call(
        daemon,
        PlaceMethod::RecordOwnedPlace {
            workspace: SpaceSelector::id(workspace),
            origin,
        },
    )
    .await?;
    Ok(())
}

pub async fn place_ownership(
    daemon: &impl Daemon,
    space: &SpaceId,
    place: &Origin,
) -> Result<PlaceOwnership> {
    request(
        daemon,
        PlaceMethod::PlaceOwnership {
            space: SpaceSelector::id(space),
            place: place.clone(),
        },
    )
    .await
}

/// Record that `watch.watcher` closes a place with `workspace`, so the
/// daemon starts another watcher once that process is gone.
pub async fn watch_place(
    daemon: &impl Daemon,
    workspace: &SpaceId,
    watch: PlaceWatch,
) -> Result<()> {
    call(
        daemon,
        PlaceMethod::WatchPlace {
            workspace: SpaceSelector::id(workspace),
            watch,
        },
    )
    .await?;
    Ok(())
}

pub async fn unwatch_place(
    daemon: &impl Daemon,
    workspace: &SpaceId,
    watch: PlaceWatch,
) -> Result<()> {
    call(
        daemon,
        PlaceMethod::UnwatchPlace {
            workspace: workspace.clone(),
            host: watch.host,
            server: watch.server,
            place: watch.place,
            watcher: watch.watcher,
        },
    )
    .await?;
    Ok(())
}

/// Close `place`, a place Shoal created for `workspace`, while the daemon
/// still records it as that workspace's.
pub async fn close_owned_place(
    daemon: &impl Daemon,
    workspace: &SpaceId,
    place: &Origin,
) -> Result<PlaceClose> {
    request(
        daemon,
        PlaceMethod::CloseOwnedPlace {
            workspace: workspace.clone(),
            place: place.clone(),
        },
    )
    .await
}
