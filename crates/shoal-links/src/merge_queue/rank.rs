use std::time::Duration;

use shoal_daemon_base::shared_polls::QueueDrivers;
use shoal_ids::member_ids::MemberId;

use crate::stable_hash::stable_hash;

/// The machines that may drive a repository's queue, first to act first.
/// `drivers` are the machines that register the repository and hold the
/// user's login for its host. `repository` is the repository's forge host
/// and path, such as `forge.example/o/r`, never a machine's own remote,
/// which two machines may spell differently.
pub fn ranking<'a>(repository: &str, drivers: &'a [MemberId]) -> Vec<&'a MemberId> {
    let mut ranked: Vec<&MemberId> = drivers.iter().collect();
    ranked.sort_by_cached_key(|machine| {
        (
            stable_hash(repository, machine.as_str()),
            machine.as_str().to_owned(),
        )
    });
    ranked.dedup();
    ranked
}

/// Whether `own` takes the queue's next step: the k-th machine in rank acts
/// once the queue made no progress for k grace periods.
pub fn drives(
    repository: &str,
    drivers: &[MemberId],
    own: &MemberId,
    without_progress: Duration,
    grace: Duration,
) -> bool {
    let ranked = ranking(repository, drivers);
    let rank = ranked.iter().position(|machine| *machine == own);
    rank.is_some_and(|rank| without_progress >= grace * rank as u32)
}

/// How long a queue waits for its next step before the next machine in
/// rank takes over: ten of the driver's rounds.
pub const GRACE: Duration = Duration::from_secs(300);

/// Whether this machine takes the queue's next step, which has `waited`
/// without progress. This machine may drive the queue, so it ranks whether
/// or not the others have heard it say so yet. Without the hub's news, as
/// outside any network, a machine drives its own queue.
pub fn takes_step(repository: &str, rank: Option<&QueueDrivers>, waited: Duration) -> bool {
    let Some(rank) = rank else {
        return true;
    };
    let mut drivers = rank.drivers.clone();
    if !drivers.contains(&rank.own) {
        drivers.push(rank.own.clone());
    }
    drives(repository, &drivers, &rank.own, waited, GRACE)
}

#[cfg(test)]
mod tests;
