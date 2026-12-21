use shoal_ids::space_ids::SpaceId;

use crate::{paths::Paths, per_daemon::PerDaemon};

static RESUMED: PerDaemon<SpaceId> = PerDaemon::new();

pub(super) fn restore(paths: &Paths, id: &SpaceId) {
    RESUMED.push(paths, id.clone());
}

#[cfg(any(test, feature = "test-support"))]
pub fn resumed(paths: &Paths) -> Vec<SpaceId> {
    RESUMED.of(paths)
}
