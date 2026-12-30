//! The dispatcher's passes, which admit the waiting entries that fit and start
//! what the daemon starts itself.
use shoal_ids::execution_ids::ExecutionId;
use shoal_protocol::space_names::SpaceName;
use shoal_store::State;
use shoal_store::agent_queue::EntryState;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    time::Duration,
};

use anyhow::{Context, Result};

use super::AgentQueue;
use super::concurrency::{Build, Controlled, JobsOfBuilds};
use super::displacers::{Taker, takers};
use super::givers::Ranked;
use super::target::{CommandHold, GiveBack, Giving, StoppedRun, give_back};
use super::{
    Grant, blockers,
    carrier::Carrier,
    entry_waits::seen_waits,
    expiry,
    held_jobs::HeldJob,
    limits::{Admission, Assumed, Waiting, Wake, Won, Work, admit},
    pooled::{ClaimedWork, PooledOffer},
    slots::Slot,
    state::{OneShotWork, Passed, WaitingOneShot, job_ending},
    store::{QueuedRow, queued_rows},
    timeline::{Running, Timeline},
    waits::{
        QueueWait, WaitRank, WaitReason, Waiter,
        store::record_waits,
        waiters::{unnamed_wait, wait_rank, waiters},
    },
    wake::StillBlocked,
    weight::Light,
};
use crate::Agents;
use crate::capacity::MachineCap;
use crate::daemon::Daemon;
use crate::follow_ups::{Call, FollowUps};
use crate::model::{EntryWait, HeldBy, QueueEntry};
use crate::state::QueueKind;
use shoal_daemon_base::alerts::AlertKind;
use shoal_daemon_base::jobs::AdmittedJob;
use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::rank::Band;
use shoal_protocol::runs::{CommandStop, Displacer};
use shoal_protocol::time::UnixTime;
use shoal_schedule::warmth::{self, AwaitedWarming};
use shoal_store::Write;
use shoal_store::transitions::Transition;

pub(super) mod updates;
use updates::Updates;

pub(crate) use shoal_schedule::overrun::PAUSE_LIMIT;

/// Why a command that stayed paused that long stopped.
const PAUSED_TOO_LONG: &str = "a pause that outlasted its limit";

/// Why a command that higher-ranked work took the memory of stopped.
const DISPLACED: &str = "higher-ranked work";

/// How long a starting entry keeps its slot without a holder: long enough for
/// a launch to hand over to the place a host opens or reconnect after a
/// daemon restart.
pub const START_GRACE: Duration = Duration::from_secs(120);

/// An admitted entry the daemon starts itself.
pub struct Start {
    pub id: QueueEntryId,
    pub name: SpaceName,
    pub env: BTreeMap<String, String>,
}

/// A queued restore as admission sees it: its agent's execution, what it
/// waits for and what carries it out once admitted.
struct QueuedRestore {
    execution: ExecutionId,
    space: SpaceId,
    /// Whether Shoal queued it on its own.
    automatic: bool,
    wake: Wake,
    carrier: Carrier,
}

impl QueuedRestore {
    /// Whether its agent holds no slot while it waits: every process of it
    /// has stopped, and it does not wait for healthy readings in its
    /// wrapper, which keeps the slot it takes back.
    fn dormant(&self) -> bool {
        self.carrier != Carrier::Wrapper || self.wake != Wake::Recovery { keeps_slot: true }
    }
}

/// What a pass granted: the entries it marks starting, and the one-shot
/// runs it let start.
#[derive(Default)]
struct Granted {
    entries: Vec<QueueEntryId>,
    oneshots: Vec<QueueEntryId>,
}

/// The records of the granted entries that leave the queue: those of the
/// entries that start once marked starting, and those of the one-shot runs.
struct Leaving {
    entries: HashMap<QueueEntryId, QueueWait>,
    oneshots: Vec<QueueWait>,
}

/// The waiting entries as admission sees them.
#[derive(Default)]
struct WaitingWork {
    entries: Vec<Waiting>,
    /// Each restore that something can carry out, by entry ID.
    restores: HashMap<QueueEntryId, QueuedRestore>,
    updates: Updates,
    /// The entries left out of `entries`, which wait before admission
    /// weighs them, with what holds each back: jobs, the entries of a space
    /// that moves, and restores that wait for the hub.
    held_out: Vec<(QueueEntryId, HeldBy)>,
    /// The executions of the restores held out for the hub or for the place
    /// a terminal restores. The daemon starts each, so its agent holds no
    /// slot while it waits.
    held_dormant: HashSet<ExecutionId>,
    /// The entries of `entries` whose tool's upstream is under a limit,
    /// which wait it out.
    upstream_limited: HashMap<QueueEntryId, HeldBy>,
    /// Which agents are light, read once for the pass while any entry waits.
    light: Light,
    /// What each waiting entry's record keeps once it starts.
    waiters: HashMap<QueueEntryId, Waiter>,
    /// Each ranked entry's rank, which its record keeps once it starts.
    ranks: HashMap<QueueEntryId, WaitRank>,
    /// The warmings each ranked entry that waits for some awaits.
    awaited_warmings: HashMap<QueueEntryId, Vec<AwaitedWarming>>,
    /// The entries left out of `entries` while their blockers hold them.
    blocked: Vec<QueueEntryId>,
    /// The paused commands among `entries`, whose admission resumes them.
    resumes: HashSet<QueueEntryId>,
    /// The entries a caller holds to start itself, or that wait for their
    /// chat's attach, which the pass leaves out.
    kept_out: Vec<QueueEntryId>,
    /// The pooled starts and CI jobs the hub offers this machine, by
    /// entry ID.
    pooled: HashMap<QueueEntryId, PooledOffer>,
    /// Each space's waiting launch or job, blocked ones included, with the
    /// band that ranks the pooled task the hub granted this machine there.
    spaced: HashMap<SpaceId, (QueueEntryId, Band)>,
    /// What each waiting entry is, which a command it displaces names.
    takers: HashMap<QueueEntryId, Taker>,
    /// What each waiting command or seed build whose key's runs predict it
    /// is expected to hold in each step from its start.
    profiles: HashMap<QueueEntryId, shoal_curves::Profile>,
}

impl WaitingWork {
    /// The restores whose restored place carries them out, which the daemon
    /// starts in no place of its own.
    fn placed_restores(&self) -> HashSet<QueueEntryId> {
        (self.restores.iter())
            .filter(|(_, restore)| restore.carrier == Carrier::Place)
            .map(|(id, _)| id.clone())
            .collect()
    }

    /// The entries admission may start: those no upstream limit holds.
    fn admissible(&self) -> Vec<Waiting> {
        (self.entries.iter())
            .filter(|entry| !self.upstream_limited.contains_key(&entry.id))
            .cloned()
            .collect()
    }

    /// What holds back the entries of `entries` that an upstream limit
    /// holds, leaving out those blockers took away.
    fn upstream_holds(&self) -> impl Iterator<Item = (QueueEntryId, HeldBy)> + '_ {
        (self.entries.iter()).filter_map(|entry| {
            Some((
                entry.id.clone(),
                self.upstream_limited.get(&entry.id)?.clone(),
            ))
        })
    }

    /// The pooled starts the hub granted this machine whose claims hold
    /// `slots`, and the won CI jobs among the `held` ones. A won job whose
    /// entry waits for its seed build claims no room, which the build may
    /// need, and keeps its claim on the hub.
    fn won(&self, slots: &[Slot], held: &[HeldJob]) -> Vec<Won> {
        let starts = (slots.iter())
            .filter_map(|slot| slot.granted.as_ref())
            .map(|space| self.won_in(space, None));
        let jobs = (held.iter())
            .filter(|job| job.won && !self.awaits_seed_in(&job.space))
            .map(|job| self.won_in(&job.space, Some(job.cost)));
        starts.chain(jobs).collect()
    }

    /// Whether the waiting launch or job of `space` waits for its seed
    /// build.
    fn awaits_seed_in(&self, space: &SpaceId) -> bool {
        (self.spaced.get(space)).is_some_and(|(entry, _)| self.awaited_warmings.contains_key(entry))
    }

    /// The pooled task the hub granted this machine in `space`, a CI job
    /// its claim expected to use `job` or else a start, with the band of
    /// the space's launch or job, or unranked before its space records one.
    /// A task whose entry admission may start now goes by that entry, so the
    /// pass claims its memory once, and a job by its entry's cost, which
    /// admission starts it by.
    fn won_in(&self, space: &SpaceId, job: Option<crate::capacity::JobCost>) -> Won {
        let (id, band) = match self.spaced.get(space) {
            Some((entry, band)) if self.is_admissible(entry) => (entry.clone(), *band),
            Some((_, band)) => (super::pooled::entry_id(space), *band),
            None => (super::pooled::entry_id(space), Band::Unranked),
        };
        let job = job.map(|claimed| self.job_cost(&id).unwrap_or(claimed));
        Won { id, band, job }
    }

    /// What the job entry `id` is expected to use; none for an entry that
    /// is no job or waits no more.
    fn job_cost(&self, id: &QueueEntryId) -> Option<crate::capacity::JobCost> {
        let entry = self.entries.iter().find(|entry| &entry.id == id)?;
        match entry.work {
            Work::Job { cost } => Some(cost),
            _ => None,
        }
    }

    /// What the claim of the pooled task `id` admission picked holds room
    /// for; none for an entry that is no pooled task.
    fn claimed(&self, id: &QueueEntryId) -> Option<ClaimedWork> {
        let entry = self.entries.iter().find(|entry| &entry.id == id)?;
        match entry.work {
            Work::Pooled if entry.light => Some(ClaimedWork::LightStart),
            Work::Pooled => Some(ClaimedWork::Start),
            Work::PooledJob { cost } => Some(ClaimedWork::Job(cost)),
            _ => None,
        }
    }

    fn is_admissible(&self, id: &QueueEntryId) -> bool {
        self.entries.iter().any(|entry| &entry.id == id) && !self.upstream_limited.contains_key(id)
    }

    /// Whether `admitted` holds an entry whose work is of `kind`.
    fn admits(&self, admitted: &[QueueEntryId], kind: fn(&Work) -> bool) -> bool {
        self.entries
            .iter()
            .any(|entry| kind(&entry.work) && admitted.contains(&entry.id))
    }

    /// The restores in `admitted`, by entry ID.
    fn admitted_restores<'a>(
        &'a self,
        admitted: &'a [QueueEntryId],
    ) -> impl Iterator<Item = (&'a QueueEntryId, &'a QueuedRestore)> {
        admitted
            .iter()
            .filter_map(|id| Some((id, self.restores.get(id)?)))
    }

    /// Whether `admitted` holds an entry that waited for healthy readings: a
    /// restore of an agent load or disk space stopped mid-turn or a one-shot
    /// run protection stopped.
    fn needs_recovery(&self, admitted: &[QueueEntryId]) -> bool {
        self.admitted_restores(admitted)
            .any(|(_, restore)| matches!(restore.wake, Wake::Recovery { .. }))
            || self.admits(admitted, |work| {
                matches!(
                    work,
                    Work::OneShot { after_stop: true }
                        | Work::Measured {
                            after_stop: true,
                            ..
                        }
                )
            })
    }

    /// What held back each waiting entry the pass did not admit: what
    /// `admission` names, its blockers, or else what it waits for besides
    /// room, which healthy readings published or not, `recovered`, decides.
    /// An entry the pass left out waits for nothing it names.
    fn wait_reasons(
        &self,
        admission: &Admission,
        recovered: bool,
    ) -> HashMap<QueueEntryId, WaitReason> {
        let mut reasons: HashMap<QueueEntryId, WaitReason> = (admission.held.iter())
            .map(|(id, held)| (id.clone(), WaitReason::of(held)))
            .collect();
        for id in &self.blocked {
            reasons.insert(id.clone(), WaitReason::Blocked);
        }
        for entry in &self.entries {
            if !admission.admitted.contains(&entry.id) {
                (reasons.entry(entry.id.clone())).or_insert(unnamed_wait(entry.work, recovered));
            }
        }
        // Entries the pass left out still wait, so their tallies go on.
        let left_out = (self.waiters.keys()).chain(&self.kept_out);
        for id in left_out.filter(|id| !admission.admitted.contains(id)) {
            reasons.entry(id.clone()).or_insert(WaitReason::Other);
        }
        reasons
    }

    /// The record of the entry `id` as it leaves for its start after
    /// `holds`, with the memory `assumed` where it has no estimate; none for a
    /// paused command's resume, or an entry the pass did not read.
    fn leaving(
        &self,
        id: &QueueEntryId,
        holds: Vec<super::waits::Hold>,
        assumed: Assumed,
    ) -> Option<QueueWait> {
        if self.resumes.contains(id) {
            return None;
        }
        let waiter = self.waiters.get(id)?.clone();
        let entry = self.entries.iter().find(|entry| entry.id == *id)?;
        let memory = match entry.work {
            Work::Measured { expected, .. } => expected,
            Work::Job { cost } | Work::PooledJob { cost } => cost.memory().or(assumed.build),
            Work::Launch { .. } | Work::Restore { .. } | Work::OneShot { .. } | Work::Pooled => {
                assumed.agent
            }
        };
        let rank = self.ranks.get(id).copied();
        Some(QueueWait::new(id.clone(), waiter, rank, memory, holds))
    }

    /// The executions of the restores whose agent holds no slot while it
    /// waits.
    fn dormant(&self) -> HashSet<ExecutionId> {
        (self.restores.values())
            .filter(|restore| restore.dormant())
            .map(|restore| restore.execution.clone())
            .chain(self.held_dormant.iter().cloned())
            .collect()
    }
}

/// What admission weighs for the waiting one-shot run `oneshot`: a review,
/// or a command or seed build at its weight and how long it is expected to
/// take.
fn oneshot_work(oneshot: &WaitingOneShot) -> Work {
    let after_stop = oneshot.after_stop;
    match oneshot.work {
        OneShotWork::Review => Work::OneShot { after_stop },
        OneShotWork::Measured(_) => Work::Measured {
            expected: oneshot.weight,
            footprint: oneshot.footprint,
            runs_for: oneshot.runs_for,
            after_stop,
        },
    }
}

impl Agents {
    /// One dispatcher pass: settle the starting and stopped entries, then start
    /// the waiting entries that fit. A pass with nothing to settle or admit
    /// claims nothing.
    pub async fn dispatch_queue(&self, daemon: &dyn Daemon) -> Result<()> {
        self.release_ended_claims().await?;
        if !self.dispatch_pending(daemon).await? {
            self.agent_queue.forget_entry_waits();
            return Ok(());
        }
        let _gate = self.claim_admission().await?;
        // First, and while admission is held too: a paused command may hold
        // what running work waits for.
        self.end_long_pauses();
        self.expire_starting_entries(daemon).await?;
        self.return_failed_starts().await?;
        self.adopt_orphaned_restores().await?;
        self.forget_resolved_restores().await?;
        self.fail_lost_renewals(daemon).await?;
        self.queue_requested_restores(daemon).await;
        self.leave_unrecovered_restores(daemon).await?;
        self.admit_waiting(daemon, None).await?;
        Ok(())
    }

    /// Admit waiting entries that fit, record what holds back the others, and
    /// start launches other than `caller`'s. Returns whether `caller`'s entry,
    /// which the caller may hold, was admitted. An admitted restore is left to
    /// its waiting agent. Nothing is admitted while the system shuts down or
    /// the machine sleeps. Requires the queue gate.
    pub async fn admit_waiting(
        &self,
        daemon: &dyn Daemon,
        caller: Option<&QueueEntryId>,
    ) -> Result<bool> {
        self.admit_with_clock(daemon, caller, UnixTime::now).await
    }

    pub(super) async fn admit_with_clock(
        &self,
        daemon: &dyn Daemon,
        caller: Option<&QueueEntryId>,
        clock: impl Fn() -> UnixTime,
    ) -> Result<bool> {
        if self.agent_queue.holds_admission() {
            return Ok(false);
        }
        self.release_blocked_reservations().await?;
        let mut work = self.waiting_work(daemon, caller).await?;
        self.hold_back_for_exit(&mut work);
        self.hold_back_blocked(daemon, &mut work).await?;
        let awaited = work.awaited_warmings.values().flatten();
        (self.agent_queue).wake_at_patience_end(warmth::next_expiry(awaited));
        hold_back_for_warmings(&mut work);
        self.hold_back_for_caches(&mut work);
        let published = self.overload_recovery.published();
        let admission = self
            .fitting_entries(daemon, &work, published.is_some(), clock())
            .await?;
        self.agent_queue.grant_jobs(&admission.grants.tokens);
        self.fail_unadmittable(daemon, &admission.unadmittable)
            .await?;
        self.record_waits(daemon, &work, &admission, published.is_some())
            .await;
        self.give_memory_back(&work, &admission);
        // The hub granted them, so what they displaced stands as for a
        // granted entry.
        self.agent_queue.claims_admitted(&admission.won);
        let admitted = (self.hold_pooled(daemon, &work, &admission)).await;
        if admitted.is_empty() {
            return Ok(false);
        }
        self.tell_alerted_restores(daemon, &work, &admitted).await?;
        let assumed = admission.assumed;
        let at_start = &admission.grants.at_start;
        let Some(granted) = self
            .grant_admission(daemon, &work, (admitted, at_start), published)
            .await
        else {
            return Ok(false);
        };
        self.mark_backfilled(&granted, &admission.backfilled);
        self.admit_granted_jobs(&work, &granted, &admission.margin_given_way);
        self.limit_to_room(&granted, &admission.margin_given_way);
        let now = clock();
        let waits = self.leaving_waits(&work, &granted, assumed, now);
        let placed = work.placed_restores();
        let starts = (self.mark_starting(daemon, granted.entries, waits, now)).await?;
        let starts = starts
            .into_iter()
            .filter(|start| !placed.contains(&start.id));
        self.start_launches(daemon, starts.collect(), caller).await
    }

    /// Hold room for each pooled start and CI job `admission` admitted of
    /// `work`, for which this machine then bids, returning the other
    /// entries it admitted. A hold that fails leaves the task in the pool
    /// for the next pass.
    async fn hold_pooled(
        &self,
        daemon: &dyn Daemon,
        work: &WaitingWork,
        admission: &Admission,
    ) -> Vec<QueueEntryId> {
        let (pooled, admitted): (Vec<_>, Vec<_>) =
            (admission.admitted.iter().cloned()).partition(|id| work.pooled.contains_key(id));
        for id in &pooled {
            let (Some(offer), Some(claimed)) = (work.pooled.get(id), work.claimed(id)) else {
                continue;
            };
            let displaces = admission.displacing.contains(id);
            if let Err(error) = daemon.pool().hold_pooled(offer, claimed, displaces).await {
                let space = &offer.space;
                crate::log!("could not hold room for the pooled task of space {space}: {error:#}");
            }
        }
        admitted
    }

    /// Tell the agent of each automatic restore in `admitted` of `work`
    /// that an alert restores while its space is still blocked what blocks
    /// it, before the restore lets it read its alerts. A pass that admits
    /// it again repeats nothing, since an identical unread alert is not
    /// queued twice.
    async fn tell_alerted_restores(
        &self,
        daemon: &dyn Daemon,
        work: &WaitingWork,
        admitted: &[QueueEntryId],
    ) -> Result<()> {
        for (_, restore) in work.admitted_restores(admitted) {
            if restore.automatic
                && (self.restore_alerted(daemon, &restore.space, &restore.execution)).await?
            {
                let why = StillBlocked::Alerted;
                self.follow_up(
                    daemon,
                    FollowUps::call(Call::StillBlocked(restore.space.clone(), why)),
                )
                .await;
            }
        }
        Ok(())
    }

    /// Leave out of `work` every entry the daemon would start while an exit
    /// holds back new work, so a stop keeps them queued for the next daemon
    /// rather than failing them; a restore its waiting wrapper carries out
    /// stays, since the exit may be waiting for it.
    fn hold_back_for_exit(&self, work: &mut WaitingWork) {
        if self.gates.exiting().is_some() {
            let restores = &work.restores;
            work.entries.retain(|entry| {
                (restores.get(&entry.id)).is_some_and(|restore| restore.carrier == Carrier::Wrapper)
            });
        }
    }

    /// Hold the runs of `work` whose exclusive caches others hold, or work
    /// ranked above them takes first, out of admission, so that they claim
    /// no memory.
    fn hold_back_for_caches(&self, work: &mut WaitingWork) {
        let requests: Vec<_> = (work.entries.iter())
            .filter_map(|entry| Some((entry.id.clone(), self.agent_queue.claims_of(&entry.id)?)))
            .collect();
        if requests.is_empty() {
            return;
        }
        let held = super::exclusive::holds(&self.store.state(), &requests);
        (work.entries).retain(|entry| !held.iter().any(|(id, _)| *id == entry.id));
        work.held_out.extend(held);
    }

    /// Record what the entries of `work` that `admission` passed over
    /// waited for, at this pass and over the passes they wait through,
    /// which healthy readings published or not, `recovered`, decides too.
    async fn record_waits(
        &self,
        daemon: &dyn Daemon,
        work: &WaitingWork,
        admission: &Admission,
        recovered: bool,
    ) {
        let mut reasons = work.wait_reasons(admission, recovered);
        let mut waits = seen_waits(&reasons, &admission.held, admission.held_machine.as_ref());
        let updated = work.held_updates(daemon, &mut waits, &mut reasons).await;
        (self.agent_queue).record_entry_waits(waits, updated, &work.kept_out);
        (self.agent_queue).observe_waits(UnixTime::now(), reasons, &admission.admitted);
    }

    /// The records of the `granted` entries of `work`, which leave the queue
    /// for their start at `now`, with the memory `assumed` where they have no
    /// estimate.
    fn leaving_waits(
        &self,
        work: &WaitingWork,
        granted: &Granted,
        assumed: Assumed,
        now: UnixTime,
    ) -> Leaving {
        let leave = |id: &QueueEntryId| {
            let holds = self.agent_queue.holds(id, now);
            work.leaving(id, holds, assumed)
        };
        Leaving {
            entries: (granted.entries.iter())
                .filter_map(|id| Some((id.clone(), leave(id)?)))
                .collect(),
            oneshots: granted.oneshots.iter().filter_map(leave).collect(),
        }
    }

    /// Record which of the one-shot runs a pass `granted` passed the
    /// booking of a build ranked above them, among the `backfilled`, so
    /// each gives way to it once it runs past its predicted end.
    fn mark_backfilled(&self, granted: &Granted, backfilled: &[QueueEntryId]) {
        let passed: Vec<_> = (granted.oneshots.iter())
            .filter(|id| backfilled.contains(id))
            .cloned()
            .collect();
        self.agent_queue.mark_backfilled(&passed);
    }

    /// Keep what admission let each granted CI job of `work` start with:
    /// the band it ranks in, which its jobs' grants compare with a
    /// booking's, and the bytes it may use where its margin gave way.
    fn admit_granted_jobs(
        &self,
        work: &WaitingWork,
        granted: &Granted,
        margin_given_way: &HashMap<QueueEntryId, u64>,
    ) {
        let jobs = (work.entries.iter())
            .filter(|entry| matches!(entry.work, Work::Job { .. } | Work::PooledJob { .. }))
            .filter(|entry| granted.entries.contains(&entry.id));
        let admitted = jobs.map(|entry| {
            let may_use = margin_given_way.get(&entry.id).copied();
            let band = entry.band;
            (entry.id.clone(), AdmittedJob { may_use, band })
        });
        self.agent_queue.admit_jobs(admitted);
    }

    /// Record the bytes each granted run that started only as its margin
    /// gave way may use, which its record counts as its estimate: a stop
    /// past them then raises its estimate, rather than start it again
    /// where it was stopped.
    fn limit_to_room(&self, granted: &Granted, margin_given_way: &HashMap<QueueEntryId, u64>) {
        let may_use: Vec<_> = (granted.oneshots.iter())
            .filter_map(|id| Some((id.clone(), *margin_given_way.get(id)?)))
            .collect();
        self.agent_queue.limit_to_room(&may_use);
    }

    /// Stop each command paused for longer than its pause limit, which may
    /// hold what the work it gave way to waits for, so neither waits for
    /// good. It runs again once it fits.
    fn end_long_pauses(&self) {
        let pauses = (self.agent_queue).long_pauses(std::time::Instant::now());
        for id in self.agent_queue.end_pauses(pauses, PAUSED_TOO_LONG) {
            crate::log!("{PAUSED_TOO_LONG}: stopped {id}");
        }
    }

    /// Have the running work that fell out of the target set give its
    /// memory back, as `admission` granted its claimants among the entries
    /// of `work`: [`give_back`] decides how, from what each displaced
    /// command holds and the machine's room for paused commands.
    fn give_memory_back(&self, work: &WaitingWork, admission: &Admission) {
        let (displaced, claimants) = (&admission.displaced, &admission.claimants);
        let holds: HashMap<QueueEntryId, CommandHold> = (displaced.iter())
            .filter_map(|giver| match &giver.work {
                Giving::Run(id) => Some((id.clone(), self.agent_queue.measured_hold(id)?)),
                Giving::Agent(_) => None,
            })
            .collect();
        let swap = match holds.is_empty() {
            true => 0,
            false => (self.agent_queue).pause_room(self.host.pause_room()),
        };
        let plan = give_back(displaced, &holds, swap, claimants);
        let stops = self.displacements(&work.takers, &plan.stops);
        self.apply_give_back(plan, stops);
    }

    /// Each of the `stops` with its stop, which names the work that took
    /// its memory as `takers` say what it is.
    fn displacements(
        &self,
        takers: &HashMap<QueueEntryId, Taker>,
        stops: &[StoppedRun],
    ) -> Vec<(QueueEntryId, CommandStop)> {
        let state = self.store.state();
        let displacer = |taker: &Taker| Displacer {
            work: taker.work,
            space: (taker.space.as_ref())
                .and_then(|id| shoal_store::tree::space_ref_of(&state, id)),
        };
        (stops.iter())
            .map(|stop| {
                let by = (stop.by.as_ref())
                    .and_then(|by| takers.get(by))
                    .map(displacer);
                (stop.id.clone(), CommandStop::Displaced { by })
            })
            .collect()
    }

    /// Pause the commands `plan` names, stop each of `stops` for its
    /// cause, and hand the plan's idle agents to the idle sweep.
    fn apply_give_back(&self, plan: GiveBack, stops: Vec<(QueueEntryId, CommandStop)>) {
        for id in plan.pauses {
            if self.agent_queue.pause_measured(&id, DISPLACED) {
                crate::log!("{DISPLACED}: paused {id}");
            }
        }
        for (id, stop) in stops {
            if (self.agent_queue).stop_measured(&id, stop, DISPLACED) {
                crate::log!("{DISPLACED}: stopped {id}");
            }
        }
        self.agent_queue.displace_agents(plan.sleeps);
    }

    /// The entries of `work` that fit beside the slots in use, and what holds
    /// back the others. `recovered` says whether healthy readings are
    /// published.
    async fn fitting_entries(
        &self,
        daemon: &dyn Daemon,
        work: &WaitingWork,
        recovered: bool,
        now: UnixTime,
    ) -> Result<Admission> {
        let weighs = !work.entries.is_empty() || self.agent_queue.controls_jobs();
        let mut admission = match weighs {
            true => self.admission(daemon, work, recovered, now).await?,
            false => Admission::default(),
        };
        admission.held.extend(work.held_out.iter().cloned());
        admission.held.extend(work.upstream_holds());
        Ok(admission)
    }

    /// One admission pass over the entries of `work`.
    async fn admission(
        &self,
        daemon: &dyn Daemon,
        work: &WaitingWork,
        recovered: bool,
        now: UnixTime,
    ) -> Result<Admission> {
        let repositories = (work.entries.iter())
            .filter_map(|entry| entry.repository.clone())
            .collect();
        let slots = self
            .occupied_slots_at(daemon, &work.dormant(), &work.light, now)
            .await;
        let held = self.held_jobs().await?;
        let jobs = self.job_activities(daemon, &held).await?;
        let (sample, mut limits) = self
            .measured_limits(daemon, repositories, &slots, &jobs.activities)
            .await?;
        limits.won = work.won(&slots, &held);
        limits.profiles = work.profiles.clone();
        let mut ranked = Ranked::default();
        if limits.budget.is_some() {
            ranked = self.memory_givers(daemon, now, limits.cap).await?;
        }
        let shedding = (self.agent_queue.controlled_runs().iter())
            .chain(&jobs.controlled)
            .any(|(_, build)| build.sheds());
        limits.jobs_of_builds = self.jobs_of_builds(sample, &ranked, (jobs.controlled, jobs.bands));
        limits.givers = ranked.givers_in_stop_order;
        let unestimated = limits.budget.map_or(0, |budget| budget.unestimated);
        limits.timeline = self.timeline(&jobs.activities, (unestimated, limits.cap), now);
        self.keep_passed(&jobs.activities, (unestimated, limits.cap), shedding);
        let occupied: Vec<_> = slots.into_iter().map(|slot| slot.repository).collect();
        Ok(Admission {
            held_machine: limits.held_machine.clone(),
            ..admit(&occupied, &work.admissible(), &limits, recovered)
        })
    }

    /// The running builds under a jobserver, the CI `jobs` among them, in
    /// the order `ranked` gives.
    fn jobs_of_builds(
        &self,
        sample: crate::capacity::HostSample,
        ranked: &Ranked,
        (jobs, mut bands): (Vec<(Build, Controlled)>, HashMap<Build, Band>),
    ) -> JobsOfBuilds {
        let healthy = sample.memory == crate::capacity::MemoryState::Healthy;
        let builds = (self.agent_queue.controlled_runs().into_iter()).chain(jobs);
        let memory = self.agent_queue.memory_reading(healthy);
        let starting = self.agent_queue.starting_runs();
        let ordered = in_rank_order(builds.collect(), &ranked.builds_highest_first);
        bands.extend(ranked.build_bands.clone());
        JobsOfBuilds {
            bands,
            ..JobsOfBuilds::new(ordered, (memory, starting))
        }
    }

    /// The running builds at `now`: the admitted commands and seed builds,
    /// and the `jobs`, where a job without an estimate counts at
    /// `unestimated`, and each at no more than `cap`; with the swap on disk
    /// that holds their margins.
    fn timeline(
        &self,
        jobs: &[crate::capacity::Activity],
        (unestimated, cap): (u64, MachineCap),
        now: UnixTime,
    ) -> Timeline {
        let commands = self.agent_queue.running_measured().into_iter();
        let commands = commands.filter_map(|run| Running::command(&run.capped(cap)));
        let jobs = (jobs.iter()).filter_map(|job| Running::job(&cap.activity(*job), unestimated));
        Timeline {
            now,
            running: commands.chain(jobs).collect(),
            swap: self.reserve_swap(),
        }
    }

    /// Keep what this pass found of the running CI `jobs`, each counted as
    /// [`Self::timeline`] counts it, and whether a build gave back tokens
    /// beyond its grant, `shedding`, for protection's thread.
    fn keep_passed(
        &self,
        jobs: &[crate::capacity::Activity],
        (unestimated, cap): (u64, MachineCap),
        shedding: bool,
    ) {
        let ends = (jobs.iter()).filter_map(|job| job_ending(&cap.activity(*job), unestimated));
        self.agent_queue.keep_passed(Passed {
            at: Some(std::time::Instant::now()),
            jobs: ends.collect(),
            shedding,
        });
    }

    /// Grant the `admitted` entries of `work` their start: wake the runners for
    /// a CI job, let each restore's waiting wrapper go and admit one-shot runs
    /// with the jobs `at_start` grants them, and record each grant for the displacements it holds. Those that waited for healthy readings use up the recovery epoch
    /// `published`, which a restore the daemon starts keeps for its agent to
    /// check. Returns what it granted, or none when a stop, reload or unsafe
    /// reading withdrew the readings since; the pass it wakes decides again.
    async fn grant_admission(
        &self,
        daemon: &dyn Daemon,
        work: &WaitingWork,
        (admitted, at_start): (Vec<QueueEntryId>, &[(QueueEntryId, u32)]),
        published: Option<u64>,
    ) -> Option<Granted> {
        if self.agent_queue.holds_admission() {
            return None;
        }
        if work.admits(&admitted, |work| matches!(work, Work::Job { .. })) {
            self.follow_up(daemon, FollowUps::call(Call::WakeJobs))
                .await;
        }
        let epoch = match work.needs_recovery(&admitted) {
            true => Some(published.and_then(|epoch| self.overload_recovery.consume(epoch))?),
            false => None,
        };
        for (id, restore) in work.admitted_restores(&admitted) {
            match (restore.carrier, restore.wake.grant(epoch)) {
                (Carrier::Wrapper | Carrier::Place, Some(grant)) => {
                    self.agent_queue.grant_restore(&restore.execution, grant);
                }
                (Carrier::Daemon, Some(Grant::Recovery(epoch))) => {
                    self.agent_queue.admit_on_recovery(id, epoch);
                }
                (Carrier::Daemon, _) | (Carrier::Wrapper | Carrier::Place, None) => {}
            }
        }
        // Before the one-shot runs leave: each is granted too.
        self.agent_queue.claims_admitted(&admitted);
        // Before the runs hear of their admission, which names their jobs.
        self.agent_queue.grant_at_start(at_start);
        let mut granted = Granted::default();
        for id in admitted {
            let admitted = self.admit_claiming(&id, AgentQueue::admit_oneshot).await;
            let admitted = admitted.unwrap_or_else(|error| {
                crate::log!("{id} could not claim its caches: {error:#}");
                Some(false)
            });
            match admitted {
                None => granted.entries.push(id),
                Some(true) => granted.oneshots.push(id),
                Some(false) => {}
            }
        }
        Some(granted)
    }

    /// The queued entries in rank order, each restore with what it waits for
    /// and what carries it out, without those a caller holds to start itself
    /// but `caller`'s own, and those nothing can carry out yet.
    async fn waiting_work(
        &self,
        daemon: &dyn Daemon,
        caller: Option<&QueueEntryId>,
    ) -> Result<WaitingWork> {
        let held = self.agent_queue.held();
        let records = self.records.clone();
        let state = self.store.state();
        let mut rows = queued_rows(&state, &*records);
        self.choose_profiles(daemon, &mut rows).await?;
        let claims = records.pool().pool_claims(&state);
        let (kept, queued): (Vec<_>, Vec<_>) =
            (rows.into_iter()).partition(|row| held.contains(&row.id) && Some(&row.id) != caller);
        let kept_out = kept.into_iter().map(|row| row.id).collect();
        let oneshots = self.agent_queue.waiting_oneshots();
        let pooled = daemon.pool().pooled_offers().await?;
        let takers = takers(&queued, &oneshots, &pooled, &claims);
        let light = self
            .pass_light(daemon, (&queued, &oneshots), &pooled)
            .await?;
        let upstream_limited = self.upstream_limited(daemon, &queued).await?;
        let hub_waits = (self.agent_queue).hub_waits(daemon.elsewhere().reaches_other_machines());
        let carriers = self.carriers();
        let place_waits = self.agent_queue.place_waits();
        let mut restores = HashMap::new();
        let mut updates = Updates::waiting(&state, &queued);
        let mut held_out = Vec::new();
        let mut held_dormant = HashSet::new();
        let pooled_spaces = claims.iter().map(|claim| claim.space.clone()).collect();
        let waiters = waiters(&queued, &oneshots, &light, &pooled_spaces);
        let resumes = (oneshots.iter())
            .filter(|oneshot| oneshot.resume)
            .map(|oneshot| oneshot.id.clone())
            .collect();
        let mut waiting = Vec::new();
        let entry_spaces = entry_spaces(&queued);
        for row in queued {
            let is_light = light.queued(&row);
            let QueuedRow {
                id,
                repository,
                kind,
                execution,
                workspace,
                started_here,
                automatic,
                job,
                mode: _,
                agent: _,
                model: _,
                moving,
                // Its blockers hold it.
                blocked: _,
                at_once,
                queued_at: _,
            } = row;
            if moving {
                held_out.push((id, HeldBy::Moving));
                continue;
            }
            if hub_waits.contains(&id) {
                held_out.push((id, HeldBy::Hub));
                held_dormant.extend(execution);
                continue;
            }
            let work = match (kind, execution, workspace) {
                (QueueKind::Job, ..) => {
                    let job = job.context("a job's entry names no job")?;
                    match job_cost(daemon, repository.as_ref(), &job).await? {
                        Ok(cost) => Work::Job { cost },
                        Err(held) => {
                            held_out.push((id, held));
                            continue;
                        }
                    }
                }
                (QueueKind::Restore, Some(execution), Some(workspace)) => {
                    if updating(&state, &workspace) {
                        continue;
                    }
                    let Some(carrier) = carriers.of(started_here, &execution) else {
                        updates.skipped(&id, HeldBy::NoWaitingWrapper);
                        continue;
                    };
                    if carrier == Carrier::Daemon && place_waits.contains(&id) {
                        held_out.push((id, HeldBy::RestoringPlace));
                        held_dormant.insert(execution);
                        continue;
                    }
                    let (wake, hold) = self
                        .checked_wake(daemon, &workspace, &execution, automatic)
                        .await?;
                    match hold {
                        Some(held @ HeldBy::OomBackoff { .. }) => held_out.push((id.clone(), held)),
                        Some(held) => updates.skipped(&id, held),
                        None => {}
                    }
                    let restore = QueuedRestore {
                        execution,
                        space: workspace,
                        automatic,
                        wake,
                        carrier,
                    };
                    let holds_slot = !restore.dormant();
                    restores.insert(id.clone(), restore);
                    Work::Restore { holds_slot, wake }
                }
                _ => Work::Launch { at_once },
            };
            waiting.push(Waiting {
                id,
                repository,
                work,
                light: is_light,
                band: Band::Unranked,
            });
        }
        let profiles = (oneshots.iter())
            .filter_map(|oneshot| Some((oneshot.id.clone(), oneshot.profile.clone()?)))
            .collect();
        let oneshots = oneshots.into_iter().map(|oneshot| Waiting {
            work: oneshot_work(&oneshot),
            id: oneshot.id,
            repository: Some(oneshot.repository),
            light: false,
            band: Band::Unranked,
        });
        waiting.extend(oneshots);
        for offer in &pooled {
            waiting.extend(pooled_work(daemon, offer, &light).await?);
        }
        let (ranks, awaited_warmings) = self.in_rank_order(daemon, &mut waiting).await?;
        let spaced = waiting_in_spaces(entry_spaces, &waiting);
        Ok(WaitingWork {
            entries: waiting,
            profiles,
            restores,
            updates,
            held_out,
            held_dormant,
            upstream_limited,
            light,
            waiters,
            ranks,
            awaited_warmings,
            blocked: Vec::new(),
            resumes,
            kept_out,
            pooled: (pooled.into_iter())
                .map(|offer| (offer.entry_id(), offer))
                .collect(),
            spaced,
            takers,
        })
    }

    /// Sort `waiting` in rank order, each entry with its band, and return
    /// each ranked entry's rank and the warmings each that waits for some
    /// awaits; an entry that arrived since the rank was read goes last,
    /// unranked.
    async fn in_rank_order(
        &self,
        daemon: &dyn Daemon,
        waiting: &mut [Waiting],
    ) -> Result<(
        HashMap<QueueEntryId, WaitRank>,
        HashMap<QueueEntryId, Vec<AwaitedWarming>>,
    )> {
        let ranked = self.ranked_queue(daemon).await?;
        let order: HashMap<QueueEntryId, (usize, Band)> = (ranked.iter())
            .enumerate()
            .map(|(index, ranked)| (ranked.id.clone(), (index, ranked.rank.band())))
            .collect();
        let place = |entry: &Waiting| order.get(&entry.id);
        for entry in waiting.iter_mut() {
            entry.band = place(entry).map_or(Band::Unranked, |(_, band)| *band);
        }
        waiting.sort_by_key(|entry| place(entry).map_or(usize::MAX, |(index, _)| *index));
        let awaited = (ranked.iter())
            .filter(|ranked| !ranked.awaits.is_empty())
            .map(|ranked| (ranked.id.clone(), ranked.awaits.clone()))
            .collect();
        Ok((ranked.into_iter().map(wait_rank).collect(), awaited))
    }

    /// Take the launches and pooled starts that blockers hold back out of
    /// the entries of `work`.
    async fn hold_back_blocked(&self, daemon: &dyn Daemon, work: &mut WaitingWork) -> Result<()> {
        let mut readiness = self.blocker_readiness(daemon).await?;
        let offers: Vec<&PooledOffer> = work.pooled.values().collect();
        readiness.extend(self.pooled_readiness(daemon, &offers).await?);
        let blocked =
            |id: &QueueEntryId| matches!(readiness.get(id), Some(blockers::Readiness::Waiting(_)));
        let (held, entries): (Vec<Waiting>, Vec<Waiting>) = std::mem::take(&mut work.entries)
            .into_iter()
            .partition(|entry| blocked(&entry.id));
        work.entries = entries;
        work.blocked = held.into_iter().map(|entry| entry.id).collect();
        Ok(())
    }

    /// Mark `admitted` entries starting at `now`, and record the waits of
    /// `leaving` that started, returning
    /// the entries the daemon starts: launches and the restores that carry
    /// a start environment.
    async fn mark_starting(
        &self,
        daemon: &dyn Daemon,
        admitted: Vec<QueueEntryId>,
        mut leaving: Leaving,
        now: UnixTime,
    ) -> Result<Vec<Start>> {
        let records = self.records.clone();
        let updated = self.updated_restores(daemon, &admitted).await;
        self.store
            .write(move |tx| {
                let moving = records.spaces().moving_spaces(&tx.state());
                let mut starts = Vec::new();
                for id in admitted {
                    if restore_held(&tx.state(), &id) {
                        continue;
                    }
                    let wait = leaving.entries.remove(&id);
                    let by = By::Admission {
                        updated: updated.contains(&id),
                    };
                    starts.extend(mark_entry_starting(tx, id, now, wait, &moving, by)?);
                }
                record_waits(tx, now, leaving.oneshots);
                Ok(starts)
            })
            .await
    }

    /// Mark the waiting `entry` starting at its caller's request,
    /// returning its start when the daemon starts it. A move of its space
    /// refuses it, even one recorded since the caller chose it.
    pub(super) async fn mark_requested_starting(
        &self,
        daemon: &dyn Daemon,
        entry: &QueueEntry,
    ) -> Result<(Option<Start>, FollowUps)> {
        let ids = std::slice::from_ref(&entry.id);
        let updated = !self.updated_restores(daemon, ids).await.is_empty();
        let kind = entry.kind;
        let (id, space) = (entry.id.clone(), entry.space_id.clone());
        let records = self.records.clone();
        self.store
            .write(move |tx| {
                let moving = records.spaces().moving_spaces(&tx.state());
                if kind == QueueKind::Restore
                    && let Some(id) = &space
                    && crate::idle_wakes::sleep::manual(&tx.state(), id)
                {
                    anyhow::bail!("manual sleep holds this restore. End manual sleep in the target space first");
                }
                let start = mark_requested(tx, id, space.as_ref(), &moving, updated)?;
                let follow_ups = if kind == QueueKind::Job {
                    FollowUps::call(Call::WakeJobs)
                } else {
                    FollowUps::default()
                };
                Ok((start, follow_ups))
            })
            .await
    }

    /// Start each admitted launch other than `caller`'s, which starts in the
    /// caller, and return whether `caller`'s was among them.
    pub async fn start_launches(
        &self,
        daemon: &dyn Daemon,
        starts: Vec<Start>,
        caller: Option<&QueueEntryId>,
    ) -> Result<bool> {
        let mut caller_admitted = false;
        for start in starts {
            if Some(&start.id) == caller {
                caller_admitted = true;
                continue;
            }
            match crate::queued_starts::spawn_start(&self.operations, &self.paths, &start) {
                Ok(()) => {
                    self.follow_up(
                        daemon,
                        FollowUps::notify(
                            Some(&start.name),
                            AlertKind::QueueStarted,
                            format!("Starting {} from the agent queue", start.name),
                        ),
                    )
                    .await;
                }
                Err(error) => {
                    self.fail_queue_entry(daemon, &start.id, &format!("{error:#}"))
                        .await?
                }
            }
        }
        Ok(caller_admitted)
    }

    /// End starting launches and restores the daemon started whose holder has
    /// been gone for the grace period, whose agent failed to start, so say
    /// so; a launch stays on its space as failed.
    async fn expire_starting_entries(&self, daemon: &dyn Daemon) -> Result<()> {
        let held = self.agent_queue.held();
        let cutoff = UnixTime::now() - START_GRACE;
        let alerting = self.alerting().await;
        let follow_ups = self
            .store
            .write(move |tx| expiry::expire_starts(tx, &alerting, &held, cutoff))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// Restart every starting entry's grace period, since no holder could
    /// reconnect while the daemon was away.
    pub async fn refresh_starting_entries(&self) -> Result<()> {
        let now = UnixTime::now();
        self.store
            .write(move |db| {
                for id in super::store::in_state(&db.state(), EntryState::Starting) {
                    super::store::record::update(db, &id, |record| record.seen_at = Some(now))?;
                }
                Ok(())
            })
            .await
    }
}

/// The space each launch among `queued` starts its agent in, each restore
/// restores an agent in and each job runs in, by entry ID. A space handed
/// over here restores its agents, which rank the slot its claim won.
fn entry_spaces(queued: &[QueuedRow]) -> HashMap<QueueEntryId, SpaceId> {
    (queued.iter())
        .filter(|row| {
            matches!(
                row.kind,
                QueueKind::Launch | QueueKind::Restore | QueueKind::Job
            )
        })
        .filter_map(|row| Some((row.id.clone(), row.workspace.clone()?)))
        .collect()
}

/// Each of the `waiting` launches and jobs in `spaces`, with the band it
/// ranks in, by its space.
fn waiting_in_spaces(
    mut spaces: HashMap<QueueEntryId, SpaceId>,
    waiting: &[Waiting],
) -> HashMap<SpaceId, (QueueEntryId, Band)> {
    (waiting.iter())
        .filter_map(|entry| Some((spaces.remove(&entry.id)?, (entry.id.clone(), entry.band))))
        .collect()
}

/// The pooled task `offer` as admission weighs it: a start as a launch of
/// its mode in its repository, which `light` weighs, a CI job as a job. None for a job this machine
/// bids no more for: its repository's permits hold it back, or the machine
/// no longer registers its repository.
async fn pooled_work(
    daemon: &dyn Daemon,
    offer: &PooledOffer,
    light: &Light,
) -> Result<Option<Waiting>> {
    let work = match (&offer.job, &offer.repository) {
        (None, _) => Work::Pooled,
        (Some(_), None) => return Ok(None),
        (Some(job), repository) => match job_cost(daemon, repository.as_ref(), job).await? {
            Ok(cost) => Work::PooledJob { cost },
            Err(_) => return Ok(None),
        },
    };
    let light = offer.job.is_none() && light.mode(offer.repository.as_ref(), offer.mode.as_ref());
    Ok(Some(Waiting {
        id: offer.entry_id(),
        repository: offer.repository.clone(),
        work,
        light,
        band: Band::Unranked,
    }))
}

/// Hold the entries of `work` that wait for warmings out of admission, so
/// other work fills the machine until those end.
fn hold_back_for_warmings(work: &mut WaitingWork) {
    for entry in std::mem::take(&mut work.entries) {
        match work.awaited_warmings.get(&entry.id) {
            Some(awaited) => work.held_out.push((entry.id, warming_hold(awaited))),
            None => work.entries.push(entry),
        }
    }
}

/// What holds back work that awaits the warmings `awaited`.
pub(super) fn warming_hold(awaited: &[AwaitedWarming]) -> HeldBy {
    HeldBy::Warming {
        caches: awaited
            .iter()
            .map(|awaited| awaited.cache.clone())
            .collect(),
        until: warmth::wait_ends(awaited),
    }
}

/// The running `builds` under a jobserver in the order `ranked` gives,
/// highest first.
fn in_rank_order(
    mut builds: Vec<(Build, Controlled)>,
    ranked: &[Build],
) -> Vec<(Build, Controlled)> {
    let rank = |build: &Build| ranked.iter().position(|ranked| ranked == build);
    builds.sort_by_key(|(build, _)| rank(build).unwrap_or(usize::MAX));
    builds
}

/// What `job` of `repository` is expected to use, or what holds it back
/// before admission weighs it: its repository's permits, all held.
async fn job_cost(
    daemon: &dyn Daemon,
    repository: Option<&shoal_ids::repository_ids::RepositoryId>,
    job: &crate::model::QueuedJob,
) -> Result<Result<crate::capacity::JobCost, HeldBy>> {
    let repository = repository.context("a job names no repository")?;
    if daemon.job_admission().job_permits_busy(repository) {
        return Ok(Err(HeldBy::Permits));
    }
    let cost = daemon.job_admission().job_cost(repository, job).await?;
    Ok(Ok(super::job_counts::waiting_job_cost(cost)))
}

fn updating(state: &State, id: &SpaceId) -> bool {
    shoal_store::spaces::workspace_state(state, id) == Some(crate::state::WorkspaceState::Updating)
}

fn restore_held(state: &State, id: &QueueEntryId) -> bool {
    shoal_store::agent_queue::get(state, id)
        .filter(|entry| entry.execution().is_some())
        .and_then(|entry| entry.space_id.as_ref())
        .is_some_and(|space| {
            updating(state, space) || crate::idle_wakes::sleep::manual(state, space)
        })
}

/// What starts a waiting entry, and whether updates wait for the agent it
/// restores.
#[derive(Clone, Copy, PartialEq, Eq)]
enum By {
    /// Admission, once what the entry waits for has come.
    Admission { updated: bool },
    /// A caller, whatever the entry still waits for.
    Request { updated: bool },
}

impl By {
    /// Whether a restore this starts has something to start a turn with. One
    /// Shoal queued on its own, as `automatic` says, waited for that.
    fn turn_due(self, automatic: bool) -> bool {
        match self {
            Self::Admission { updated } => updated || automatic,
            Self::Request { updated } => updated,
        }
    }
}

/// Mark the waiting entry `id` starting, recording its `wait`,
/// and return its start when the daemon starts it. An entry that left the
/// queue, or that another pass started, is not this pass's to start. One
/// whose space a move recorded since its admission took keeps waiting,
/// rather than failing to register its agent.
fn mark_entry_starting(
    tx: &Write<'_>,
    id: QueueEntryId,
    now: UnixTime,
    wait: Option<QueueWait>,
    moving: &HashSet<SpaceId>,
    by: By,
) -> Result<Option<Start>> {
    if entry_space_moving(&tx.state(), &id, moving) {
        return Ok(None);
    }
    match super::store::transition(tx, &id, &[EntryState::Queued], EntryState::Starting) {
        Transition::Moved => {}
        Transition::Stale(_) | Transition::Gone => return Ok(None),
    }
    record_waits(tx, now, wait);
    super::store::record::update(tx, &id, |record| record.seen_at = Some(now))?;
    let state = tx.state();
    let Some(entry) = super::store::record::entry(&state, &id) else {
        return Ok(None);
    };
    let queued = entry.queued;
    if let (Some(space), Some(execution)) = (entry.space(), entry.core.execution()) {
        let due = by.turn_due(queued.automatic());
        crate::first_turns::restoring(tx, space, execution, due);
    }
    let env = queued.env().cloned();
    let name: SpaceName = queued.entry().name.clone();
    Ok(env.map(|env| Start { id, name, env }))
}

/// Mark the waiting entry `id` starting as [`mark_entry_starting`] does, refusing it while a recorded move takes
/// its `space`.
fn mark_requested(
    tx: &Write<'_>,
    id: QueueEntryId,
    space: Option<&SpaceId>,
    moving: &HashSet<SpaceId>,
    updated: bool,
) -> Result<Option<Start>> {
    if let Some(space) = space {
        crate::moving::ensure_not_moving(&tx.state(), moving, space)?;
    }
    let by = By::Request { updated };
    mark_entry_starting(tx, id, UnixTime::now(), None, moving, by)
}

/// Whether the space the entry `id` starts in is among the `moving` ones.
pub(super) fn entry_space_moving(
    state: &State,
    id: &QueueEntryId,
    moving: &HashSet<SpaceId>,
) -> bool {
    let entry = shoal_store::agent_queue::get(state, id);
    (entry.and_then(|entry| entry.space_id.as_ref())).is_some_and(|space| moving.contains(space))
}

#[cfg(test)]
mod tests;
