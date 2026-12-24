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
/// once the queue made no progress for k − 1 grace periods.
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

/// What this machine has heard of the machines that may drive a queue.
#[derive(Debug, Clone, Copy)]
pub enum Hearing<'a> {
    /// This machine joined no network and drives its own queue.
    Alone,
    /// This machine belongs to a network whose news has not reached it,
    /// as before its link's first roster or while the link is down, and
    /// last heard of this many other machines that may drive the queue.
    Unheard {
        others: usize,
    },
    Heard(&'a QueueDrivers),
}

impl Hearing<'_> {
    /// Whether another machine drives the queue, as far as this one heard:
    /// while the hub is away, one it last heard of drives on.
    pub fn driven_elsewhere(&self) -> bool {
        match self {
            Self::Alone => false,
            Self::Unheard { others } => *others > 0,
            Self::Heard(rank) => (rank.drivers.iter()).any(|machine| *machine != rank.own),
        }
    }
}

/// Whether this machine takes the queue's next step, which has `waited`
/// without progress. This machine may drive the queue, so it ranks whether
/// or not the others have heard it say so yet. A machine of a network that
/// has not heard the others cannot know its rank, so it waits as the last
/// in rank would among those it last heard, and at least one grace period:
/// the queue goes on while the hub is away, never earlier than its rank
/// would let this machine act.
pub fn takes_step(repository: &str, hearing: Hearing<'_>, waited: Duration) -> bool {
    let rank = match hearing {
        Hearing::Alone => return true,
        Hearing::Unheard { others } => {
            let periods = u32::try_from(others.max(1)).unwrap_or(u32::MAX);
            return waited >= GRACE.saturating_mul(periods);
        }
        Hearing::Heard(rank) => rank,
    };
    let mut drivers = rank.drivers.clone();
    if !drivers.contains(&rank.own) {
        drivers.push(rank.own.clone());
    }
    drives(repository, &drivers, &rank.own, waited, GRACE)
}

#[cfg(test)]
mod tests;
