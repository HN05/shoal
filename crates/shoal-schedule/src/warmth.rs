//! How long waiting work waits for the warmings of the caches it needs.
use std::time::Duration;

use shoal_time::UnixTime;

/// A cache waiting work needs, with the longest it waits for a warming that
/// would bring it useful outputs, none where it waits without limit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Demand {
    pub cache: String,
    pub limit: Option<Duration>,
}

/// A warming, queued or running, that waiting work awaits now, until its
/// patience ends.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AwaitedWarming {
    pub cache: String,
    pub until: Option<UnixTime>,
}

impl Demand {
    /// What work that has waited `since` still awaits at `now`, none once
    /// its patience ended.
    pub fn awaited(&self, since: UnixTime, now: UnixTime) -> Option<AwaitedWarming> {
        let until = self.limit.map(|limit| since + limit);
        (until.is_none_or(|until| now < until)).then(|| AwaitedWarming {
            cache: self.cache.clone(),
            until,
        })
    }
}

/// When work stops waiting for every one of `awaited`, none where one has no
/// limit or nothing is awaited.
pub fn wait_ends(awaited: &[AwaitedWarming]) -> Option<UnixTime> {
    let ends: Option<Vec<UnixTime>> = awaited.iter().map(|awaited| awaited.until).collect();
    ends?.into_iter().max()
}

/// When the first of `awaited` is given up, none where none has a limit.
pub fn next_expiry<'a>(awaited: impl IntoIterator<Item = &'a AwaitedWarming>) -> Option<UnixTime> {
    awaited
        .into_iter()
        .filter_map(|awaited| awaited.until)
        .min()
}

#[cfg(test)]
mod tests;
