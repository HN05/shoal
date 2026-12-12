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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Settle {
    Keep,
    /// The grant the hub still holds runs its start again.
    Forget,
    /// The hub
    /// keeps the space's number for this machine only while its space is
    /// `recorded` here; a removed one released it.
    Settled {
        recorded: bool,
    },
}

#[derive(Default)]
pub(super) struct Grants(pub(super) HashMap<SpaceId, Vec<CarriedLogin>>);

impl Grants {
    pub(super) fn hold(&self, space: &SpaceId) -> bool {
        self.0.contains_key(space)
    }

    pub(super) fn carried(&self, space: &SpaceId) -> &[CarriedLogin] {
        self.0.get(space).map_or(&[], Vec::as_slice)
    }
}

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

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SettleJob {
    Keep,
    Forget,
    GiveBack,
    Release,
}

/// A job it won that waits for room stays, since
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

/// Without a hub, nothing grants a bid, takes a CI job's claim back or
/// continues a hand-over here.
pub(super) fn forgotten_without_hub(step: Step, work: Work) -> bool {
    step == Step::Bidding || matches!(work, Work::Job { .. } | Work::Handover)
}

/// What a machine does about its claim of a space handed over, whose
/// agent's slot it holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SettleHandover {
    /// Nothing: it bids, the hub grants it the space, or its import has
    /// yet to queue the space's agents, which then start in the slot.
    Keep,
    /// Start the space's waiting agents in the slot, then forget the claim:
    /// the hub ended the grant, and the space is here and prepared, which
    /// an import an earlier run carried out may have left with its agents
    /// waiting.
    Start,
    /// Forget the claim: the space did not come here.
    Forget,
}

/// Where the space of a claim of a space handed over stands on this
/// machine.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Arrival {
    Absent,
    /// Recorded here, its workspace still set up, after which its import
    /// queues its agents, whichever daemon run started it.
    Preparing,
    Prepared,
}

/// What to do about a claim at `step` of a space handed over, which the
/// hub `granted` this machine or not, which this daemon run is `importing`
/// or not, and whose space stands here as `arrival` says.
pub(super) fn settle_handover(
    step: Step,
    granted: bool,
    (importing, arrival): (bool, Arrival),
) -> SettleHandover {
    match arrival {
        _ if step == Step::Bidding || granted || importing => SettleHandover::Keep,
        Arrival::Preparing => SettleHandover::Keep,
        Arrival::Prepared => SettleHandover::Start,
        Arrival::Absent => SettleHandover::Forget,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum RecordJob {
    Queue,
    Confirm,
    GiveBack,
}

/// `shoal queue start` grants a job whatever the offers said. Queueing one
/// again that admission started would fail on its space, which its
/// workspace holds, and give a running job back.
pub(super) fn record_job(job: ClaimedJob, runs: bool) -> RecordJob {
    match job {
        ClaimedJob::Gone if runs => RecordJob::Queue,
        ClaimedJob::Gone => RecordJob::GiveBack,
        ClaimedJob::Waiting | ClaimedJob::Held | ClaimedJob::Started => RecordJob::Confirm,
    }
}

/// A job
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

pub(super) fn kept_notice(number: SpaceNumber, name: &SpaceName) -> String {
    format!(
        "Space {number} {name} stays on this machine without its agent's start: a hold, a done mark or a space below it came while a crash cut off its start; shoal start --in {number} starts it",
        number = Selector::from(number)
    )
}

/// Whoever set that priority
/// was allowed it where they set it, so the caller's own cap refuses none
/// it did not give itself.
pub(super) fn replayed_by(mut caller: Vouched, priority: Option<Priority>) -> Vouched {
    if let (Vouched::Space(vouched), Some(priority)) = (&mut caller, priority) {
        vouched.priority = vouched.priority.max(priority);
    }
    caller
}

/// A claimer reports the space it recorded before the hub takes its row
/// out of the pool, and the space is then the claimer's.
pub(super) fn unrecorded(entries: Vec<PoolEntry>, listed: &HashSet<SpaceId>) -> Vec<PoolEntry> {
    (entries.into_iter())
        .filter(|entry| !listed.contains(&entry.task.space))
        .collect()
}

pub(super) fn above_pool(entries: &[PoolEntry], above: &SpaceId) -> SpaceId {
    let mut above = above.clone();
    // A tree has no more levels than spaces, which bounds a cycle.
    for _ in 0..=entries.len() {
        let Some(entry) = entries.iter().find(|entry| entry.task.space == above) else {
            return above;
        };
        above = entry.task.parent.clone();
    }
    SpaceId::root()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Record {
    Run,
    Again,
    Recorded,
}

/// A launch missing once the claim recorded it was cancelled here, which
/// stands.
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

pub(super) fn admits(room: &Capacity) -> bool {
    room.paused.is_none() && !room.away
}

pub(super) fn offers(
    entries: Vec<PoolEntry>,
    machine: Option<&Machine>,
    (joined, labels): (&[Machine], &Labels),
    directory: &Directory,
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
            let scarcity = offered_scarcity(&entry.task, machine, (joined, labels), directory)?;
            Some(Offer {
                scarcity,
                task: entry.task,
            })
        })
        .collect()
}

pub(super) fn scarcity(task: &PooledTask, joined: &[Machine], labels: &Labels) -> u32 {
    let taking = (joined.iter()).filter(|machine| takes(task, machine, labels));
    taking.count().try_into().unwrap_or(u32::MAX)
}

/// What a machine heard of its bid's call.
#[derive(Debug)]
pub(super) enum Heard {
    Won(Box<PooledTask>),
    Lost,
    /// The hub keeps the bid in its window, which stays open.
    Pending,
    /// The call never left the machine, so the hub never heard it.
    Unsent,
    /// The call went without an answer, so the hub may have kept the bid.
    Unanswered,
}

/// What a machine does about its claim once it heard of its bid.
#[derive(Debug)]
pub(super) enum AfterBid {
    /// Record the start or job it won.
    Record(Box<PooledTask>),
    /// Drop the claim, freeing its room.
    Drop,
    /// Keep the claim, which bids again on the next look at the pool.
    Keep,
}

/// Whether, after the machine `heard` of its bid, the hub may keep that bid
/// in its window, none where the call tells nothing of it.
pub(super) fn keeps(heard: &Heard) -> Option<bool> {
    match heard {
        Heard::Pending | Heard::Unanswered => Some(true),
        Heard::Won(_) | Heard::Lost => Some(false),
        Heard::Unsent => None,
    }
}

/// What a machine does about its claim once it `heard` of its bid, where
/// the hub `may_keep` an earlier bid of the claim in its window. A call that
/// never left proves only that the hub never heard that call: a claim
/// whose earlier bid it may keep holds its room until the hub answers, so
/// no grant goes to room the machine released.
pub(super) fn after_bid(heard: Heard, may_keep: bool) -> AfterBid {
    match heard {
        Heard::Won(task) => AfterBid::Record(task),
        Heard::Lost => AfterBid::Drop,
        Heard::Pending | Heard::Unanswered => AfterBid::Keep,
        Heard::Unsent if may_keep => AfterBid::Keep,
        Heard::Unsent => AfterBid::Drop,
    }
}

/// How a machine's bid for a pooled task stands before it joins the bids'
/// window, by the task's entry in the pool.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Standing {
    /// The hub granted the task to the bidder, which wins it again under
    /// the task's blocker `revision`.
    Granted { revision: u64 },
    /// The task left the pool, another machine has it, or `shoal stop`
    /// keeps it from every claim.
    Lost,
    /// The task waits for the window to grant it.
    Open,
}

/// How the bid of `machine` stands on the task of `entry`, none where the
/// task left the pool.
pub(super) fn standing(entry: Option<&PoolEntry>, machine: &MemberId) -> Standing {
    let Some(entry) = entry else {
        return Standing::Lost;
    };
    match &entry.grant {
        Some(grant) if &grant.machine == machine => Standing::Granted {
            revision: entry.task.blocker_revision(),
        },
        Some(_) => Standing::Lost,
        None if !takes_bids(entry) => Standing::Lost,
        None => Standing::Open,
    }
}

/// Whether the task of `entry` takes bids: not while `shoal stop` keeps it
/// from every claim, so its bidders free the room they hold for it rather
/// than wait out its window.
pub(super) fn takes_bids(entry: &PoolEntry) -> bool {
    !entry.stopped
}

/// The machine's room decides nothing: its admission does.
pub(super) fn takes(task: &PooledTask, machine: &Machine, labels: &Labels) -> bool {
    let polled = |job: &QueuedJob| {
        (task.request.origin.as_deref())
            .is_some_and(|origin| labels.cover(&machine.id, origin, &job.job.labels))
    };
    let elsewhere = task.handover().is_none_or(|(from, _)| from != &machine.id);
    elsewhere && task.request.fits_registered(machine) && task.job().is_none_or(polled)
}

/// How many of the `joined` machines fit `task`, where `machine` may run it
/// by the space it follows: one for the machine that runs that space.
fn offered_scarcity(
    task: &PooledTask,
    machine: &Machine,
    (joined, labels): (&[Machine], &Labels),
    directory: &Directory,
) -> Option<u32> {
    let followed = task.follows().map(|source| followed(directory, source));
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

/// Where the space `source` names stands in the hub's `directory`: as it
/// lists the space, else on the machine that claims it, which holds the
/// space before it first reports it.
pub(super) fn followed(directory: &Directory, source: &SpaceSelector) -> Followed {
    let selects = |listed: &&Listed| source.selects(&listed.space.id, listed.space.number);
    if directory.pooled.iter().any(|listed| selects(&listed)) {
        return Followed::Pooled;
    }
    if let Some(listed) = directory.spaces.iter().find(selects) {
        return Followed::On(listed.machine.clone());
    }
    (directory.claimant(source)).map_or(Followed::Gone, |machine| Followed::On(machine.clone()))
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

pub(super) const LOOK_EVERY: Duration = Duration::from_secs(5);

#[cfg(test)]
mod tests;
