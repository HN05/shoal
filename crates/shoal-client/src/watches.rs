use anyhow::Result;
use shoal_protocol::protocol::WatchMethod;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::watches::{SavedWatch, WatchedChanges};
use shoal_selectors::Path;

use crate::connection::{Daemon, request};

/// Save a watch of each of `paths` for the space `space`, or for the
/// caller's own.
pub async fn save(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
    paths: Vec<Path>,
    on: WatchedChanges,
) -> Result<Vec<SavedWatch>> {
    request(daemon, WatchMethod::SaveWatches { space, paths, on }).await
}

/// End the watches of `paths`; those it ended.
pub async fn end(
    daemon: &impl Daemon,
    space: Option<SpaceSelector>,
    paths: Vec<Path>,
) -> Result<Vec<SavedWatch>> {
    request(daemon, WatchMethod::EndWatches { space, paths }).await
}

/// The saved watches of the space `space`; without one, the caller's own,
/// or for the user those of every space of this machine.
pub async fn list(daemon: &impl Daemon, space: Option<SpaceSelector>) -> Result<Vec<SavedWatch>> {
    request(daemon, WatchMethod::ListWatches { space }).await
}
