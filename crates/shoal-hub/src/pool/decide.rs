//! What a machine does about the pooled starts and CI jobs it claimed, and
//! which pooled tasks the hub offers a machine: decisions over what the hub
//! lists and what the machine records, without I/O.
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
    directory::{Directory, Listed},
    pool::{Offer, PoolEntry, PooledTask},
    routing::Vouched,
};
use shoal_protocol::placement::snapshot::{Capacity, Machine, Snapshot};
use shoal_protocol::priority::Priority;
use shoal_protocol::{
    model::QueuedJob,
    space_names::{SpaceName, SpaceSelector},
};
use shoal_schedule::placement::{Balanced, Placer, fitting::Fits};

use super::{
    claims::{Step, Work},
    jobs::labels::Labels,
};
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
#[derive(Default)]
pub(super) struct Grants(pub(super) HashMap<SpaceId, Vec<CarriedLogin>>);

impl Grants {
    /// Whether the hub still grants this machine the task of `space`, whose
    /// grant then runs again here.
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
/// here as `job`, while the hub holds its grant, `granted`, or not, and the
/// machine goes `dark` or not. A job goes back at once where it cannot start
/// here: the machine goes dark, or its permit pool filled between its grant
/// and its runner's claim. One it won that waits for room stays, since
/// admission held room for it when it bid. One it queued itself goes back
/// as it waits, since no bid held room for it.
pub(super) fn settle_job(step: Step, job: ClaimedJob, granted: bool, dark: bool) -> SettleJob {
    match (step, job) {
        (_, ClaimedJob::Started) => SettleJob::Forget,
        // The bid or the grant settles it, as it queues the job.
        (Step::Bidding, _) if !dark => SettleJob::Keep,
        (Step::Claimed, ClaimedJob::Gone) if granted && !dark => SettleJob::Keep,
        (Step::Bidding, _) | (_, ClaimedJob::Gone) => SettleJob::Release,
        (_, ClaimedJob::Held) => SettleJob::GiveBack,
        (Step::Queued, ClaimedJob::Waiting) => SettleJob::GiveBack,
        (_, ClaimedJob::Waiting) if dark => SettleJob::GiveBack,
        (_, ClaimedJob::Waiting) => SettleJob::Keep,
    }
}

/// Whether a machine in no hub forgets its claim at `step` of `work`, which
/// no hub settles: a bid, which no hub grants, and a CI job's claim, which
/// no hub takes back. A job queued here stays in the queue as a job of its
/// own.
pub(super) fn forgotten_without_hub(step: Step, work: Work) -> bool {
    step == Step::Bidding || matches!(work, Work::Job { .. })
}

/// What a machine does with a CI job the hub granted it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordJob {
    /// Queue it here, in its space under its number.
    Queue,
    /// Only confirm it: an earlier pass queued it, whose confirmation did
    /// not reach the hub, and it waits or runs here still.
    Confirm,
    /// Give it back to the pool: this machine's runner does not run it.
    GiveBack,
}

/// What to do with a CI job the hub granted this machine, which stands
/// here as `job`, and which this machine's runner `runs` or not, as
/// `shoal queue start` grants it whatever the offers said. Queueing one
/// again that admission started would fail on its space, which its
/// workspace holds, and give a running job back.
pub(super) fn record_job(job: ClaimedJob, runs: bool) -> RecordJob {
    match job {
        ClaimedJob::Gone if runs => RecordJob::Queue,
        ClaimedJob::Gone => RecordJob::GiveBack,
        ClaimedJob::Waiting | ClaimedJob::Held | ClaimedJob::Started => RecordJob::Confirm,
    }
}

/// Whether `shoal queue start` started the CI job the hub granted this
/// machine, where starting its waiting entry ended as `started`, and the job
/// then stands here as `job`, its entry `waiting` still or not. A job
/// admission started first, or whose entry the runner took over meanwhile,
/// started as asked. A start refused while the entry still waits did not,
/// nor did a job that stands nowhere here.
pub(super) fn started_now(
    started: anyhow::Result<()>,
    (waiting, job): (bool, ClaimedJob),
) -> anyhow::Result<()> {
    match (started, waiting, job) {
        (Err(error), true, _) => Err(error),
        (started, _, ClaimedJob::Gone) => Err(started.err().unwrap_or_else(|| {
            anyhow::anyhow!("this machine did not queue the job it was granted")
        })),
        _ => Ok(()),
    }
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

/// Whether a machine of `room` admits new work, rather than going dark as
/// it pauses or goes away.
pub(super) fn admits(room: &Capacity) -> bool {
    room.paused.is_none() && !room.away
}

/// The ungranted tasks of `entries` that no stop holds and `machine`, as
/// it last reported, takes, each with how many of the `joined` machines
/// take it, as [`takes`] says by the runners' `labels`, and by the space
/// each follows, as `whereabouts` puts it. A machine that has not reported
/// takes none.
pub(super) fn offers(
    entries: Vec<PoolEntry>,
    machine: Option<&Machine>,
    (joined, labels): (&[Machine], &Labels),
    whereabouts: &Whereabouts,
) -> Vec<Offer> {
    let Some(machine) = machine else {
        return Vec::new();
    };
    let offered = |entry: &PoolEntry| {
        entry.grant.is_none() && !entry.stopped && takes(&entry.task, machine, labels)
    };
    (entries.into_iter())
        .filter(offered)
        .filter_map(|entry| {
            let scarcity = offered_scarcity(&entry.task, machine, (joined, labels), whereabouts)?;
            Some(Offer {
                scarcity,
                task: entry.task,
            })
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

/// How many of the `joined` machines fit `task`, where `machine` may run it
/// by the space it follows: one for the machine that runs that space.
fn offered_scarcity(
    task: &PooledTask,
    machine: &Machine,
    (joined, labels): (&[Machine], &Labels),
    whereabouts: &Whereabouts,
) -> Option<u32> {
    let followed = task.follows().map(|source| followed(whereabouts, source));
    if !runs_following(followed.as_ref(), &machine.id) {
        return None;
    }
    Some(match followed {
        Some(Followed::On(_)) => 1,
        _ => scarcity(task, joined, labels),
    })
}

/// Whether `machine` may run a start that follows the space `followed`
/// says how it stands, if it follows one: only the machine that runs that
/// space, and none while it waits in the pool too.
pub(super) fn runs_following(followed: Option<&Followed>, machine: &MemberId) -> bool {
    match followed {
        None | Some(Followed::Gone) => true,
        Some(Followed::On(owner)) => owner == machine,
        Some(Followed::Pooled) => false,
    }
}

/// Where the hub's records put the spaces pooled starts follow: as its
/// `directory` lists them, else on the machine that `claimed` each, which
/// holds the space before it first reports it.
pub(super) struct Whereabouts<'a> {
    pub directory: &'a Directory,
    pub claimed: HashMap<SpaceId, MemberId>,
}

/// Where the space a pooled start follows stands, as the hub's records
/// put it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Followed {
    /// A machine records it, which alone runs the start.
    On(MemberId),
    /// It waits in the pool too, so no machine runs the start yet.
    Pooled,
    /// The directory lists it nowhere and no machine claims it. Any
    /// machine may claim the start, whose copy then fails as the start's
    /// coordinator hears.
    Gone,
}

/// Where the space `source` names stands in `whereabouts`.
pub(super) fn followed(whereabouts: &Whereabouts, source: &SpaceSelector) -> Followed {
    let directory = whereabouts.directory;
    let selects = |listed: &&Listed| source.selects(&listed.space.id, listed.space.number);
    if directory.pooled.iter().any(|listed| selects(&listed)) {
        return Followed::Pooled;
    }
    if let Some(listed) = directory.spaces.iter().find(selects) {
        return Followed::On(listed.machine.clone());
    }
    let claimant = (source.given_id()).and_then(|id| whereabouts.claimed.get(id));
    claimant.map_or(Followed::Gone, |machine| Followed::On(machine.clone()))
}

/// The machine a start that follows a space starts on now, as `followed`
/// says where that space runs: its machine, which `named`, where given,
/// must be. Refused while no machine records that space.
pub(super) fn following_machine<'a>(
    followed: &Followed,
    named: Option<&'a Member>,
    directory: &'a Directory,
) -> Result<Option<&'a Member>, String> {
    let owner = match followed {
        Followed::Gone => return Ok(named),
        Followed::Pooled => {
            return Err(
                "it copies a space that waits in the hub's pool, so it starts once a machine claims that space"
                    .to_owned(),
            );
        }
        Followed::On(owner) => owner,
    };
    let owner = (directory.machine(owner))
        .ok_or_else(|| "the machine that runs the space it copies left the network".to_owned())?;
    match named {
        Some(named) if named.id != owner.id => Err(format!(
            "it copies a workspace of machine {}, which starts it",
            owner.name
        )),
        _ => Ok(Some(owner)),
    }
}

/// The machine the pooled `task` starts on now: the one the directory
/// lists as `named`, where it is among the connected `machines` and takes
/// the task, as [`takes`] says by the runners' `labels`, else the one
/// `balanced` ranks first among those that take it, else the first of them.
/// Refused, saying why, where none does.
pub(super) fn starting_machine(
    task: &PooledTask,
    machines: &[Machine],
    (named, labels): (Option<&Member>, &Labels),
) -> Result<MemberId, String> {
    let taking: Vec<Machine> = (machines.iter())
        .filter(|machine| takes(task, machine, labels))
        .cloned()
        .collect();
    if let Some(named) = named {
        let machine = machines.iter().find(|machine| machine.id == named.id);
        let machine = machine.ok_or_else(|| {
            let name = &named.name;
            format!("machine {name} is offline, so it cannot start the space now")
        })?;
        return match taking.iter().any(|taker| taker.id == machine.id) {
            true => Ok(machine.id.clone()),
            false => Err(not_taken(task, &machine.name)),
        };
    }
    let snapshot = Snapshot {
        request: task.request.clone(),
        machines: taking.clone(),
    };
    let placed = Balanced
        .place(&snapshot)
        .chosen()
        .map(|placed| placed.machine.clone());
    let first = || taking.first().map(|machine| machine.id.clone());
    placed.or_else(first).ok_or_else(|| match task.job() {
        None => "no connected machine can run the start".to_owned(),
        Some(_) => "no connected machine's runner takes the job".to_owned(),
    })
}

/// Why the machine named `name` does not take `task`.
fn not_taken(task: &PooledTask, name: &str) -> String {
    match task.job() {
        None => {
            format!("machine {name} cannot run the start: it lacks its repository, mode or agent")
        }
        Some(_) => format!(
            "machine {name} cannot run the job: its runner lacks the repository or the job's labels"
        ),
    }
}

/// How often a machine looks at the pool again, beside the hub's word that
/// the pool changed.
pub(super) const LOOK_EVERY: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests;
