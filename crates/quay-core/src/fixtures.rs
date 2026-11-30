//! Records and models the core's tests build on.
use std::path::Path;

use shoal_ids::space_ids::SpaceNumber;
use shoal_protocol::{
    subscriptions::records::{Record, SpaceRecord},
    test_support,
    time::UnixTime,
};

pub(crate) const REPOSITORY: &str = "r1";

pub(crate) fn at(seconds: i64) -> UnixTime {
    UnixTime::from_seconds(seconds)
}

/// The ready workspace `id`, numbered `number`, of [`REPOSITORY`] on the
/// branch `branch`, started at `started`.
pub(crate) fn workspace(id: &str, number: u32, branch: &str, started: i64) -> SpaceRecord {
    let workspace = test_support::workspace(id, REPOSITORY, branch, Path::new("/work"));
    let mut space = test_support::space(&workspace);
    space.number = SpaceNumber::new(number);
    space.started_at = at(started);
    SpaceRecord { space, agent: None }
}

pub(crate) fn space(record: SpaceRecord) -> Record {
    Record::Space(Box::new(record))
}
