//! The feedback policy on the simulated machine: what it reads and learns of
//! the builds, and what its decisions do.
use std::collections::{BTreeMap, HashMap};
use std::time::Duration;

use shoal_curves::Curve;
use shoal_daemon_base::run_usage::{RunHistory, RunKey};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    feedback::{
        self, ALL_FREED, Action, Before, Build, Decision, Hold, Stand, Tokens, cpu,
        growth::{Coverage, Growths},
        response::Responses,
        stall,
    },
    scheduler::Scheduler,
    snapshot::Snapshot,
    stopping,
};

use super::reacting::{Leave, TokensDue};
use super::{Machine, Pass, State, Work, band, ranked};
use crate::model::HeldBy;
use crate::queue::replay::{RunCurve, RunOf, STEP};

#[cfg(test)]
mod tests;

/// What the machine learned of its responses and its runs.
#[derive(Debug, Default)]
pub(super) struct Learned {
    responses: Responses,
    coverage: Coverage,
    keys: HashMap<(RepositoryId, String), OfKey>,
    /// What the runs of every key show, for a build whose key has none.
    any: Option<OfKey>,
    /// When the last action other than a start shows.
    settles: Option<UnixTime>,
    /// When the coverage last gave way.
    calm_since: Option<UnixTime>,
}

/// What the runs of a key show, from `runs` runs of its repository.
#[derive(Debug, Clone)]
struct OfKey {
    runs: usize,
    response: Duration,
    growths: Growths,
    longest_idle: Option<Duration>,
    /// The thousandths of a core they used from their start.
    cores: Option<u64>,
}

impl Learned {
    pub(super) fn lost_work(&mut self) {
        self.coverage.lost_work();
    }

    /// The response to plan by: the slowest measured, and before any the
    /// time between two readings, which none is faster than.
    fn response(&self) -> Duration {
        self.responses.slowest().unwrap_or(STEP)
    }

    /// What the runs of `run` show, and how much of their growth to cover.
    /// Without any, all that the runs of every key show: nothing says which
    /// of them it is like.
    fn of(&mut self, history: &History<'_>, run: Option<&RunOf>) -> (OfKey, Coverage) {
        match run.and_then(|run| self.of_key(history, run)) {
            Some(own) => (own, self.coverage),
            None => (self.of_any(history), Coverage::default()),
        }
    }

    fn of_key(&mut self, history: &History<'_>, run: &RunOf) -> Option<OfKey> {
        let runs = history.0.get(&run.repository)?;
        let key = (run.repository.clone(), format!("{:?}", run.key));
        let response = self.response();
        let known = self.keys.get(&key);
        let fresh = known.filter(|of| of.runs == runs.runs() && of.response == response);
        let of = match fresh {
            Some(of) => of.clone(),
            None => {
                let of = OfKey::of(runs, &run.key, response);
                self.keys.insert(key, of.clone());
                of
            }
        };
        (!of.growths.is_empty()).then_some(of)
    }

    fn of_any(&mut self, history: &History<'_>) -> OfKey {
        let runs = history.0.values().map(|runs| runs.runs()).sum();
        let response = self.response();
        let known = self.any.as_ref();
        if let Some(any) = known.filter(|any| any.runs == runs && any.response == response) {
            return any.clone();
        }
        let all: Vec<OfKey> = (history.0.values())
            .flat_map(|runs| (runs.keys().into_iter()).map(|key| OfKey::of(runs, &key, response)))
            .collect();
        let any = OfKey {
            runs,
            response,
            growths: Growths::merged(all.iter().map(|of| &of.growths)),
            longest_idle: all.iter().filter_map(|of| of.longest_idle).max(),
            cores: all.iter().filter_map(|of| of.cores).max(),
        };
        self.any = Some(any.clone());
        any
    }
}

struct History<'a>(BTreeMap<&'a RepositoryId, &'a RunHistory>);

impl OfKey {
    fn of(runs: &RunHistory, key: &RunKey, response: Duration) -> Self {
        let curves = runs.curves(key);
        let read: Vec<RunCurve> = curves.iter().filter_map(RunCurve::of).collect();
        let idle =
            (curves.iter()).map(|curve| stall::longest_idle(curve.step(), millicores(curve)));
        let used = (curves.iter()).map(|curve| {
            (
                curve.step(),
                millicores(curve).map(|used| used.map(u64::from)),
            )
        });
        Self {
            runs: runs.runs(),
            response,
            growths: Growths::within(response, read.iter().map(RunCurve::held)),
            longest_idle: idle.max(),
            cores: cpu::from_start(response, used),
        }
    }
}

/// The thousandths of a core `curve` used in each step, none where nothing
/// read it.
fn millicores(curve: &Curve) -> impl Iterator<Item = Option<u32>> {
    (curve.steps().iter()).map(|step| step.as_ref()?.millicores)
}

impl Machine {
    /// One pass of the feedback policy over the builds, and of the daemon's
    /// admission over the agents.
    pub(super) fn follow_feedback(
        &mut self,
        scheduler: &dyn Scheduler,
        mut learned: Learned,
        step: Duration,
    ) {
        let builds = self.builds(scheduler, &mut learned);
        let machine = self.reading(&builds, &learned);
        let decision = feedback::decide(&machine, &builds);
        self.learn(&mut learned, &machine, &builds, &decision);
        let pass = self.agents_pass(scheduler, &decision);
        self.account(&pass, step);
        self.apply(pass);
        self.learned = Some(learned);
        for action in decision.actions {
            self.carry_out(scheduler, action);
        }
    }

    /// Record how long the memory of the builds that ended took to leave the
    /// readings.
    pub(super) fn ends_showed(&mut self, ended: &[QueueEntryId]) {
        let build = ended.iter().any(|id| {
            (self.work.iter()).any(|work| work.arrival.id == *id && work.arrival.is_run())
        });
        if let Some(learned) = self.learned.as_mut().filter(|_| build) {
            learned.responses.record(self.reaction.delay + STEP);
        }
    }

    /// The builds that wait, run or are frozen, in the order of the queue
    /// down to their first arrival.
    fn builds(&self, scheduler: &dyn Scheduler, learned: &mut Learned) -> Vec<Build> {
        let snapshot = Snapshot {
            entries: self.entries(|work| work.arrival.is_run(), |work| work.arrival.at),
            spaces: self.spaces.clone(),
            ..Snapshot::default()
        };
        let (order, ranks) = ranked(scheduler, &snapshot);
        let repositories = self.estimator.repositories();
        let history = History(
            repositories
                .filter_map(|repository| Some((repository, self.estimator.runs_of(repository)?)))
                .collect(),
        );
        let by_id: HashMap<&QueueEntryId, &Work> = (self.work.iter())
            .map(|work| (&work.arrival.id, work))
            .collect();
        (order.iter())
            .filter_map(|id| {
                let work = by_id.get(id)?;
                let (of, coverage) = learned.of(&history, work.arrival.run.as_ref());
                Some(Build {
                    id: id.clone(),
                    band: band(ranks.get(id)),
                    stand: work.stand(self.now, learned.response(), &of, self.reaction.tokens),
                    before: work.before,
                    growth: work.may_grow(learned.response(), coverage, &of),
                    // Where no run recorded its cores it may use all of them.
                    to_show: work
                        .fresh(learned.response())
                        .then(|| of.cores.unwrap_or(u64::MAX)),
                })
            })
            .collect()
    }

    fn reading(&self, builds: &[Build], learned: &Learned) -> feedback::Machine {
        let others: u64 = (self.work.iter())
            .filter(|work| work.running() && !work.arrival.is_run())
            .map(Work::resident)
            .sum();
        let freeing = (self.work.iter())
            .map(|work| match work.leaving.map(|leaving| leaving.how) {
                Some(Leave::StopForProtection) => work.resident(),
                Some(Leave::Pause | Leave::Freeze) | None => work.to_swap,
            })
            .sum();
        let response = learned.response();
        let paging = self.reaction.paging;
        let in_use = self.in_use();
        let level = u64::from(self.settings.overload.warning.cpu_used_percent);
        feedback::Machine {
            in_use,
            freeing,
            start_below: self.memory.work,
            limit: self.memory.critical,
            others,
            free_swap: self.free_swap().unwrap_or(u64::MAX),
            swaps_in_time: paging.map_or(u64::MAX, |rate| rate.saturating_mul(response.as_secs())),
            pause_frees: (self.reaction.pause_frees * f64::from(ALL_FREED)) as u32,
            busy: self.cores.busy_over(response),
            may_keep_busy: self.cores.capacity() * level / 100,
            settling: learned.settles.is_some_and(|settles| self.now < settles)
                || (self.work.iter())
                    .any(|work| work.leaving.is_some() || work.tokens_due.is_some()),
            response_known: learned.responses.slowest().is_some() || builds.is_empty(),
        }
    }

    /// Learn from the pass: work lost past the limit raises the coverage,
    /// and a calm response that held a build back lowers it.
    fn learn(
        &self,
        learned: &mut Learned,
        machine: &feedback::Machine,
        builds: &[Build],
        decision: &Decision,
    ) {
        let stops = |action: &Action| matches!(action, Action::Stop(_) | Action::FreeOutside);
        if machine.in_use > machine.limit && decision.actions.iter().any(stops) {
            learned.coverage.lost_work();
            learned.calm_since = None;
        }
        let settles = |action: &Action| !matches!(action, Action::Start(_));
        if decision.actions.iter().any(settles) {
            learned.settles = Some(self.now + learned.response() + STEP);
            return;
        }
        let fresh = |build: &&Build| build.stand == Stand::Waiting && build.before == Before::New;
        let held = (builds.iter().filter(fresh))
            .any(|build| matches!(decision.held.get(&build.id), Some(Hold::Memory { .. })));
        let since = *learned.calm_since.get_or_insert(self.now);
        if held && self.now.duration_since(since) >= learned.response() {
            let steps = learned.keys.values().map(|of| of.growths.len()).max();
            learned.coverage.held_in_calm(steps.unwrap_or(1));
            learned.calm_since = Some(self.now);
        }
    }

    /// The daemon's admission over the agents, which wait for no build, with
    /// what `decision` holds the builds back for.
    fn agents_pass(&self, scheduler: &dyn Scheduler, decision: &Decision) -> Pass {
        let mut pass = self.pass_over(scheduler, |work| work.agent());
        for (id, hold) in &decision.held {
            let held = match *hold {
                Hold::Memory { needs, left } => HeldBy::Memory {
                    needed: needs,
                    left,
                    whole_machine: false,
                },
                Hold::Cpu => {
                    let reading = self.cores.reading(&self.settings.overload);
                    HeldBy::Cpu {
                        busy: reading.busy.unwrap_or_default().round() as u8,
                        level: reading.level,
                    }
                }
                Hold::Settling => continue,
            };
            pass.admission.held.insert(id.clone(), held);
        }
        for action in &decision.actions {
            if let Action::Start(id) = action {
                pass.admission.admitted.push(id.clone());
            }
        }
        pass
    }

    pub(super) fn carry_out(&mut self, scheduler: &dyn Scheduler, action: Action) {
        match action {
            // The pass started it already.
            Action::Start(_) => {}
            Action::Thaw(id) => self.start(&id, None),
            Action::Freeze(id) => {
                self.leave_by_id(&id, Leave::Freeze);
            }
            Action::Swap(id, bytes) => {
                if let Some(work) = self.find(&id) {
                    work.to_swap = bytes;
                }
                if self
                    .work
                    .iter()
                    .any(|work| work.arrival.id == id && work.paused())
                {
                    self.swap_out(&id, bytes);
                }
            }
            Action::Stop(id) if self.paused_too_long(&id) => self.stop(&id),
            Action::Stop(id) => {
                self.leave_by_id(&id, Leave::StopForProtection);
            }
            Action::WithholdTokens(id) => self.withhold(&id, true),
            Action::ReturnTokens(id) => self.withhold(&id, false),
            Action::FailTooLarge(id) => self.fail_too_large(&id),
            Action::FreeOutside => self.free_outside(scheduler),
        }
    }

    /// Take the tokens of `id` back, or return them, once the machine reacts.
    fn withhold(&mut self, id: &QueueEntryId, withheld: bool) {
        let due = self.now + self.reaction.delay;
        if let Some(work) = self.find(id) {
            work.tokens_due = Some(TokensDue { due, withheld });
        }
        self.take_effect();
    }

    fn paused_too_long(&self, id: &QueueEntryId) -> bool {
        (self.work.iter()).any(|work| work.arrival.id == *id && work.paused_too_long(self.now))
    }

    fn fail_too_large(&mut self, id: &QueueEntryId) {
        let now = self.now;
        if let Some(work) = self.find(id) {
            let (ran, foreseen) = (work.ran, work.foreseen);
            work.start_over(now);
            work.state = State::TooLarge;
            self.tallies.lost(ran, foreseen);
            self.tallies.too_large += 1;
        }
        self.release_followers(id, now);
    }

    /// Stop a review, else the first agent of the stop order.
    fn free_outside(&mut self, scheduler: &dyn Scheduler) {
        let order = scheduler.stop_order(&self.snapshot());
        let agent = || {
            (order.stops().iter())
                .filter(|stop| matches!(stop.work, stopping::Work::Agent { .. }))
                .find_map(|stop| self.stopped_by(stop))
        };
        if let Some(index) = self.newest_review().or_else(agent) {
            self.leave(index, Leave::StopForProtection);
        }
    }
}

impl Work {
    pub(super) fn running(&self) -> bool {
        matches!(self.state, State::Running { .. })
    }

    fn stand(&self, now: UnixTime, response: Duration, of: &OfKey, tokens: bool) -> Stand {
        if (self.leaving).is_some_and(|leaving| leaving.how == Leave::StopForProtection) {
            return Stand::Stopping;
        }
        let jobs = if tokens { self.jobs() } else { 1 };
        match self.state {
            State::Running { .. } if self.leaving.is_none() => Stand::Running {
                holds: self.resident(),
                tokens: match (jobs, self.withheld) {
                    (_, Some(held)) => Tokens::Withheld { jobs, held },
                    (1, None) => Tokens::None,
                    (jobs, None) => Tokens::Granted { jobs },
                },
                stalled: stall::stalled(self.idle_for, response, of.longest_idle),
            },
            _ if self.paused() || self.running() => Stand::Frozen {
                resident: self.resident().saturating_sub(self.to_swap),
                swapped: self.swapped + self.to_swap,
                too_long: self.paused_too_long(now),
            },
            _ => Stand::Waiting,
        }
    }

    /// What it may grow by within `response`: a run that waits or has yet to
    /// run that long what its key's runs reached from their start.
    fn may_grow(&self, response: Duration, coverage: Coverage, of: &OfKey) -> Option<u64> {
        let from_start = of.growths.from_start(coverage);
        let later = of.growths.later(coverage);
        match (self.running() || self.paused(), self.fresh(response)) {
            (true, true) => {
                let left = from_start.map(|reached| reached.saturating_sub(self.holds()));
                later.max(left)
            }
            (true, false) => later,
            (false, _) => from_start,
        }
    }

    /// Whether it waits to run from its start or has yet to run for
    /// `response`.
    pub(super) fn fresh(&self, response: Duration) -> bool {
        !(self.running() || self.paused()) || self.ran < response
    }
}
