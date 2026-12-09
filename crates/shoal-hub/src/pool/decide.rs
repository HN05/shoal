//! What a machine does about the pooled starts and CI jobs it claimed,
//! which CI job it claims next, and which pooled tasks the hub offers a
//! machine: decisions over what the hub lists and what the machine
//! records, without I/O.
use shoal_selectors::Selector;
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use shoal_ids::member_ids::MemberId;
use shoal_ids::space_ids::{SpaceId, SpaceNumber};
use shoal_protocol::hub::pool::CarriedLogin;
use shoal_protocol::hub::{
    Member,
    pool::{Claimable, Offer, PoolEntry, PooledTask},
    routing::Vouched,
};
use shoal_protocol::placement::snapshot::{Capacity, Machine, Request, Snapshot};
use shoal_protocol::priority::Priority;
use shoal_protocol::{model::QueuedJob, space_names::SpaceName};
use shoal_schedule::placement::{Balanced, Placer, fitting::Fits};
use tokio::time::Instant;

use super::{claims::Step, jobs::labels::Labels};
use crate::daemon::{ClaimedJob, PooledStart};

/// What a machine does about a start it claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Settle {
    /// Nothing: its bid has yet to settle, or its launch waits in this
    /// machine's queue.
    Keep,
    /// Forget the claim, which a crash cut off before its launch was
    /// recorded: the grant the hub still holds runs its start again.
    Forget,
    /// Confirm its grant, then forget the claim: its agent started, or its
    /// recorded space or launch went, so nothing of it runs again. The hub
    /// keeps the space's number for this machine only while its space is
    /// `recorded` here; a removed one released it.
    Settled { recorded: bool },
}

/// What this machine knows of the grants the hub holds for it: each
/// granted space, with the user's logins its grant carries.
pub(super) struct Grants(pub(super) HashMap<SpaceId, Vec<CarriedLogin>>);

impl Grants {
    /// Whether the hub still grants this machine the start of `space`,
    /// which then runs again here.
    pub(super) fn hold(&self, space: &SpaceId) -> bool {
        self.0.contains_key(space)
    }

    /// The user's logins the grant of `space` carries, none where the hub
    /// holds no grant of it.
    pub(super) fn carried(&self, space: &SpaceId) -> &[CarriedLogin] {
        self.0.get(space).map_or(&[], Vec::as_slice)
    }
}

/// What to do about a claim at `step` whose start stands here as `start`,
/// none without its space.
pub(super) fn settle(step: Step, start: Option<PooledStart>) -> Settle {
    match (step, start) {
        (Step::Bidding, _) | (Step::Claimed | Step::Recorded, Some(PooledStart::Queued)) => {
            Settle::Keep
        }
        (Step::Claimed, None | Some(PooledStart::Unqueued)) => Settle::Forget,
        (Step::Claimed, Some(PooledStart::Started))
        | (Step::Recorded, Some(PooledStart::Started | PooledStart::Unqueued)) => {
            Settle::Settled { recorded: true }
        }
        (Step::Recorded, None) => Settle::Settled { recorded: false },
        // A CI job's claim, which `settle_job` decides instead.
        (Step::Queued, _) => Settle::Keep,
    }
}

/// What a machine does about a CI job it claimed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SettleJob {
    /// Nothing: it waits here, or its bid or grant has yet to settle.
    Keep,
    /// Forget the claim: admission started the job, which stays here.
    Forget,
    /// Take the job out of the queue here and give it back to the pool,
    /// which keeps its space and number.
    GiveBack,
    /// Give the job back to the pool, which has it no more here: it left
    /// the queue, as when it was passed over, or the machine goes dark
    /// before it queued the job.
    Release,
}

/// What to do about a job this machine claimed at `step`, which stands
/// here as `job`, while the machine goes `dark` or not. A job goes back at
/// once where it cannot start here: the machine goes dark, or its permit
/// pool filled between its grant and its runner's claim. One that waits
/// for room stays, since admission held room for it when it bid.
pub(super) fn settle_job(step: Step, job: ClaimedJob, dark: bool) -> SettleJob {
    match (step, job) {
        (_, ClaimedJob::Started) => SettleJob::Forget,
        // The bid or the grant settles it, as it queues the job.
        (Step::Bidding, _) | (Step::Claimed, ClaimedJob::Gone) if !dark => SettleJob::Keep,
        (Step::Bidding, _) | (_, ClaimedJob::Gone) => SettleJob::Release,
        (_, ClaimedJob::Held) => SettleJob::GiveBack,
        (_, ClaimedJob::Waiting) if dark => SettleJob::GiveBack,
        (_, ClaimedJob::Waiting) => SettleJob::Keep,
    }
}

/// What a machine does with a CI job the hub granted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordJob {
    /// Queue it here, in its space under its number.
    Queue,
    /// Only confirm it: an earlier pass queued it, whose confirmation did
    /// not reach the hub, and it waits or runs here still.
    Confirm,
}

/// What to do with a CI job the hub granted this machine, which stands
/// here as `job`. Queueing one again that admission started would fail on
/// its space, which its workspace holds, and give a running job back.
pub(super) fn record_job(job: ClaimedJob) -> RecordJob {
    match job {
        ClaimedJob::Gone => RecordJob::Queue,
        ClaimedJob::Waiting | ClaimedJob::Held | ClaimedJob::Started => RecordJob::Confirm,
    }
}

/// How long a machine that gave a CI job back leaves it to the others before
/// it claims it again: its own wait and the claim step of the machine
/// ranked next, so that one has its turn.
pub(super) const RECLAIM_AFTER: Duration = Duration::from_secs(30);

/// Whether a machine that gave a CI job back at `given_back` may claim it
/// again at `now`.
pub(super) fn reclaims(given_back: Instant, now: Instant) -> bool {
    now.duration_since(given_back) >= RECLAIM_AFTER
}

/// What the space above the pooled start of space `number` named `name`
/// hears once a hold, a done mark or a space below kept its space, which a
/// crash cut off before its launch was queued: nothing starts its agent but
/// the user.
pub(super) fn kept_notice(number: SpaceNumber, name: &SpaceName) -> String {
    format!(
        "Space {number} {name} stays on this machine without its agent's start: a hold, a done mark or a space below it came while a crash cut off its start; shoal start --in {number} starts it",
        number = Selector::from(number)
    )
}

/// `caller`, which made a pooled start, as its claimer replays the start:
/// vouching for at least the task's `priority`. Whoever set that priority
/// was allowed it where they set it, so the caller's own cap refuses none
/// it did not give itself.
pub(super) fn replayed_by(mut caller: Vouched, priority: Option<Priority>) -> Vouched {
    if let (Vouched::Space(vouched), Some(priority)) = (&mut caller, priority) {
        vouched.priority = vouched.priority.max(priority);
    }
    caller
}

/// The entries of `entries` whose space no machine lists among `listed`.
/// A claimer reports the space it recorded before the hub takes its row
/// out of the pool, and the space is then the claimer's.
pub(super) fn unrecorded(entries: Vec<PoolEntry>, listed: &HashSet<SpaceId>) -> Vec<PoolEntry> {
    (entries.into_iter())
        .filter(|entry| !listed.contains(&entry.task.space))
        .collect()
}

/// The space that takes what is told up to `above`: `above` itself unless
/// it waits among `entries`, else the nearest space above it that waits in
/// none of them; none for space 0.
pub(super) fn above_pool(entries: &[PoolEntry], above: &SpaceId) -> Option<SpaceId> {
    let mut above = above.clone();
    // A tree has no more levels than spaces, which bounds a cycle.
    for _ in 0..=entries.len() {
        let Some(entry) = entries.iter().find(|entry| entry.task.space == above) else {
            return Some(above);
        };
        above = entry.task.parent.clone()?;
    }
    None
}

/// What a machine does to record the start the hub granted it, before it
/// confirms the grant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Record {
    /// Run the start, which records its space and queues its launch.
    Run,
    /// Remove the space a start cut off before its launch recorded, then
    /// run the start again.
    Again,
    /// Nothing: an earlier run here recorded the space and its launch, as
    /// before a crash or a lost confirmation.
    Recorded,
}

/// How to record a granted start whose claim here is at `step` and whose
/// space stands here as `start`, none without it. A claim that recorded
/// its launch needs nothing more: a launch missing then was cancelled
/// here, which stands. A bid the grant settles records as a claim does.
pub(super) fn record(step: Step, start: Option<PooledStart>) -> Record {
    match (step, start) {
        (Step::Recorded, _) => Record::Recorded,
        (Step::Bidding | Step::Claimed, None) => Record::Run,
        (Step::Bidding | Step::Claimed, Some(PooledStart::Unqueued)) => Record::Again,
        (Step::Bidding | Step::Claimed, Some(PooledStart::Queued | PooledStart::Started)) => {
            Record::Recorded
        }
        (Step::Queued, _) => Record::Recorded,
    }
}

/// Whether a machine of `room` admits new work, and so claims CI jobs,
/// which `machine.max_jobs` limits apart from agents: the runner says
/// whether it has room for each.
pub(super) fn admits(room: &Capacity) -> bool {
    room.paused.is_none() && !room.away
}

/// The CI job among `claimable` to claim now: the highest priority, then
/// the longest queued, of those whose delay has passed since `seen` first
/// saw them.
pub(super) fn next_claim<'a>(
    claimable: &'a [Claimable],
    seen: &HashMap<SpaceId, Instant>,
    now: Instant,
) -> Option<&'a Claimable> {
    let due = |claimable: &&Claimable| {
        let first = seen.get(&claimable.task.space).copied().unwrap_or(now);
        now.saturating_duration_since(first) >= claimable.delay()
    };
    (claimable.iter().filter(due)).min_by(|a, b| {
        let key = |claimable: &Claimable| {
            let priority = claimable.task.priority.unwrap_or_default();
            (std::cmp::Reverse(priority), claimable.task.queued_at)
        };
        key(a).cmp(&key(b))
    })
}

/// The ungranted tasks of `entries` that no stop holds and `machine`, as
/// it last reported, takes, each with how many of the `joined` machines
/// take it, as [`takes`] says by the runners' `labels`. A machine that has
/// not reported takes none.
pub(super) fn offers(
    entries: Vec<PoolEntry>,
    machine: Option<&Machine>,
    (joined, labels): (&[Machine], &Labels),
) -> Vec<Offer> {
    let Some(machine) = machine else {
        return Vec::new();
    };
    let offered = |entry: &PoolEntry| {
        entry.grant.is_none() && !entry.stopped && takes(&entry.task, machine, labels)
    };
    (entries.into_iter())
        .filter(offered)
        .map(|entry| Offer {
            scarcity: scarcity(&entry.task, joined, labels),
            task: entry.task,
        })
        .collect()
}

/// How many of the `joined` machines take `task`, as [`takes`] says.
pub(super) fn scarcity(task: &PooledTask, joined: &[Machine], labels: &Labels) -> u32 {
    let taking = (joined.iter()).filter(|machine| takes(task, machine, labels));
    taking.count().try_into().unwrap_or(u32::MAX)
}

/// Whether `machine` takes `task` by what it registered: a start it fits,
/// or a CI job of a repository whose runner `labels` say it polls for the
/// job's labels. Its room decides nothing: its admission does.
fn takes(task: &PooledTask, machine: &Machine, labels: &Labels) -> bool {
    let polled = |job: &QueuedJob| {
        (task.request.origin.as_deref())
            .is_some_and(|origin| labels.cover(&machine.id, origin, &job.job.labels))
    };
    task.request.fits_registered(machine) && task.job().is_none_or(polled)
}

/// The machine a pooled start of `request` starts on now: the one the
/// directory lists as `named`, where it is among the connected `machines`
/// and fits the task, else the one `balanced` ranks first, else the first
/// that fits it. Refused, saying why, where none does.
pub(super) fn starting_machine(
    request: &Request,
    machines: &[Machine],
    named: Option<&Member>,
) -> Result<MemberId, String> {
    let fitting = |machine: &&Machine| request.fits_registered(machine);
    if let Some(named) = named {
        let machine = machines.iter().find(|machine| machine.id == named.id);
        let machine = machine.ok_or_else(|| {
            let name = &named.name;
            format!("machine {name} is offline, so it cannot start the space now")
        })?;
        return match fitting(&machine) {
            true => Ok(machine.id.clone()),
            false => Err(format!(
                "machine {} cannot run the start: it lacks its repository, mode or agent",
                machine.name
            )),
        };
    }
    let snapshot = Snapshot {
        request: request.clone(),
        machines: machines.to_vec(),
    };
    let placed = Balanced
        .place(&snapshot)
        .chosen()
        .map(|placed| placed.machine.clone());
    let first = || {
        machines
            .iter()
            .find(fitting)
            .map(|machine| machine.id.clone())
    };
    placed
        .or_else(first)
        .ok_or_else(|| "no connected machine can run the start".to_owned())
}

/// How often a machine looks at the pool again, beside the hub's word that
/// the pool changed.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests;
