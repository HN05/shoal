//! Admission by [`PlannedStarts`]: builds start where their forecasts place
//! them, in the ranking's order, and displace nothing. Agents start as under
//! the daemon's admission.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use shoal_ids::queue_entry_ids::QueueEntryId;
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    plan::{Agents, Place, Room, Shared},
    scheduler::Scheduler,
};

use super::{Machine, Pass, State, Work, pool::Claim};
use crate::model::HeldBy;
use crate::queue::foretold::{Forecasts, Foretold, RunOf};
use crate::queue::planned::{
    Build, Conditions, Outcome, PlannedStarts, RequestKey, RunningBuild, Runs, WaitingBuild,
};
use crate::queue::waits::WaitKind;

/// What planned starts carry from one pass to the next.
#[derive(Debug, Default)]
pub(super) struct Planned {
    forecasts: Forecasts,
    making: Option<Making>,
    starts: PlannedStarts,
}

/// A forecast that is made from the runs recorded as it began.
#[derive(Debug)]
struct Making {
    of: RunOf,
    foretold: Option<Foretold>,
    ready: UnixTime,
}

impl Planned {
    pub(super) fn recorded(&mut self, ended: &[RunOf], now: UnixTime) {
        for run in ended {
            self.forecasts.recorded(run, now);
        }
    }

    #[cfg(test)]
    pub(super) fn keeps(&self, run: &RunOf) -> bool {
        self.forecasts.age(run).made.is_some()
    }
}

/// Where a build stands as a pass begins.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    Waits,
    /// It waits at its rank as any other, though the limits on jobs count it.
    Won,
    /// It runs, or its bid is open.
    HoldsRoom,
}

impl Work {
    /// None for one that is done.
    fn stage(&self) -> Option<Stage> {
        match (&self.state, self.claim) {
            (State::Running { .. }, _) | (State::Waiting { .. }, Some(Claim::Bidding { .. })) => {
                Some(Stage::HoldsRoom)
            }
            (State::Waiting { .. }, Some(Claim::Won)) => Some(Stage::Won),
            (State::Waiting { .. }, Some(Claim::Offered { .. }) | None) => Some(Stage::Waits),
            (State::Done { .. } | State::TooLarge, _) => None,
        }
    }

    fn holds_room(&self) -> bool {
        self.stage() == Some(Stage::HoldsRoom)
    }

    fn build(&self) -> bool {
        self.measured() || self.arrival.kind == WaitKind::Job
    }

    /// What is left of its run as its own course so far foretells it, and for
    /// one yet to start, what its command's forecast says.
    fn foretold(&self, forecasts: &Forecasts) -> Option<Foretold> {
        if self.running() || self.paused() {
            let outlook = self.followed.as_ref()?.outlook()?;
            return Foretold::at(&outlook, self.jobs());
        }
        let known = forecasts.known(self.arrival.run.as_ref()?);
        known.foretold().cloned()
    }

    fn request(&self) -> RequestKey {
        RequestKey(self.arrival.id.to_string())
    }

    fn planned(&self, foretold: Option<Foretold>) -> Build {
        Build {
            id: self.arrival.id.clone(),
            request: self.request(),
            of: (self.arrival.run.as_ref()).map(|run| (run.repository.clone(), run.key.clone())),
            foretold,
            estimate: self.expected(),
            holds: self.holds_now(),
        }
    }

    fn holds_now(&self) -> u64 {
        match self.state {
            State::Running { .. } => self.holds(),
            _ => 0,
        }
    }
}

impl Machine {
    /// One admission pass that places the builds by their forecasts.
    pub(super) fn planned_pass(&self, scheduler: &dyn Scheduler, planned: &mut Planned) -> Pass {
        let mut pass = self.pass_over(scheduler, Work::agent);
        let (order, _) = super::ranked(scheduler, &self.snapshot());
        self.make_forecasts(&order, planned);
        let builds = self.eligible(&order, |work| work.build() && !work.holds_room());
        let waiting: Vec<WaitingBuild> = (builds.iter())
            .map(|work| self.waiting_build(work, planned))
            .collect();
        let running = self.running_builds(planned);
        let starting: HashSet<&QueueEntryId> = pass.admission.admitted.iter().collect();
        let conditions = Conditions {
            now: self.now,
            room: self.planned_room(&starting, self.held_by_bids(&running)),
            assumed: self.assumed(),
        };
        (planned.starts).keep(&self.present_builds(), self.now);
        let outcomes = (planned.starts).pass(&conditions, &running, &waiting, |starting| {
            self.refused_jobs(starting)
        });
        for (work, (id, outcome)) in builds.into_iter().zip(outcomes) {
            let held = match outcome {
                Outcome::Starts => {
                    work.admit_to(&mut pass.admission);
                    continue;
                }
                Outcome::Refused(held) => held,
                Outcome::Waits(Place::Booked { after, .. }) => self.booked(work, after),
                Outcome::Waits(_) => self.held(work),
            };
            pass.admission.held.insert(id, held);
        }
        pass
    }

    fn present_builds(&self) -> HashSet<RequestKey> {
        let gone = |work: &&Work| matches!(work.state, State::Done { .. } | State::TooLarge);
        (self.work.iter().filter(|work| work.build() && !gone(work)))
            .map(Work::request)
            .collect()
    }

    /// The jobs among `starting` that the CPU holds back.
    fn refused_jobs(&self, starting: &[&QueueEntryId]) -> HashMap<QueueEntryId, HeldBy> {
        let cpu = self.cores.reading(&self.settings.overload);
        let works = || (self.work.iter()).filter(|work| work.arrival.kind == WaitKind::Job);
        let counted = |work: &Work| matches!(work.stage(), Some(Stage::Won | Stage::HoldsRoom));
        let mut jobs = works().filter(|work| counted(work)).count() as u32;
        (starting.iter())
            .filter(|id| works().any(|work| work.arrival.id == ***id && !counted(work)))
            .filter_map(|id| match cpu.fits_job(jobs) {
                Ok(()) => {
                    jobs += 1;
                    None
                }
                Err(held) => Some(((*id).clone(), held)),
            })
            .collect()
    }

    /// The machine beside its agents, those this pass is `starting` included.
    /// `held_by_bids` is measured as free.
    fn planned_room(&self, starting: &HashSet<&QueueEntryId>, held_by_bids: u64) -> Room {
        let agents = self.work.iter().filter(|work| work.agent());
        let (running, starts): (Vec<&Work>, Vec<&Work>) = (agents)
            .filter(|work| work.running() || starting.contains(&work.arrival.id))
            .partition(|work| work.running());
        let held: u64 = running.iter().map(|work| work.holds_now()).sum();
        let about_to_hold: u64 = (starts.iter())
            .map(|work| work.expected().unwrap_or(0))
            .sum();
        let outside = self.outside.growth(self.now) + self.outside.margin(self.now);
        Room {
            memory: self.memory.work.saturating_sub(outside),
            swap: self.reserve_swap(),
            millicores: None,
            free: (self.memory.work).saturating_sub(self.in_use() + about_to_hold + held_by_bids),
            agents: Agents {
                memory: held + about_to_hold,
                millicores: 0,
            },
            shared: Shared::default(),
        }
    }

    /// The bytes that the open bids among `running` take as their jobs start.
    fn held_by_bids(&self, running: &[RunningBuild]) -> u64 {
        (running.iter().filter(|run| run.runs.is_none()))
            .map(|run| {
                let need = run.build.foreseen(self.assumed()).need;
                need.demand.memory.high.at(0)
            })
            .sum()
    }

    /// What a build that nothing foretells counts at.
    pub(super) fn assumed(&self) -> u64 {
        self.memory.work / 4
    }

    /// The builds that run or are about to. One without readings counts as
    /// it did while it waited.
    pub(super) fn running_builds(&self, planned: &Planned) -> Vec<RunningBuild> {
        let builds = self.work.iter().filter(|work| work.build());
        (builds.filter(|work| work.holds_room()))
            .map(|work| RunningBuild {
                build: work.planned(work.foretold(&planned.forecasts)),
                runs: match work.state {
                    State::Running { since, .. } => Some(Runs {
                        since,
                        for_: work.ran,
                    }),
                    _ => None,
                },
            })
            .collect()
    }

    /// Work that was stopped waits until the memory in use has recovered.
    pub(super) fn waiting_build(&self, work: &Work, planned: &Planned) -> WaitingBuild {
        WaitingBuild {
            build: work.planned(work.foretold(&planned.forecasts)),
            paused: work.paused(),
            after_stop: work.after_stop,
            ready: !work.after_stop || self.in_use() <= self.memory.work,
        }
    }

    /// Make the forecasts that are due, as far as the time each takes lets it.
    /// `order` is the queue's.
    pub(super) fn make_forecasts(&self, order: &[QueueEntryId], planned: &mut Planned) {
        let places: HashMap<&QueueEntryId, usize> =
            order.iter().enumerate().map(|(at, id)| (id, at)).collect();
        let waits = |work: &&Work| work.build() && work.waiting();
        let mut waiting: Vec<&Work> = self.work.iter().filter(waits).collect();
        // A job this machine bids for has no place, and waits all the same.
        waiting.sort_by_key(|work| places.get(&work.arrival.id).copied().unwrap_or(usize::MAX));
        (planned.forecasts).keep(waiting.iter().filter_map(|work| work.arrival.run.as_ref()));
        let mut began = self.now;
        loop {
            match planned.making.take() {
                Some(making) if making.ready > self.now => {
                    planned.making = Some(making);
                    return;
                }
                Some(making) => {
                    began = making.ready;
                    planned.forecasts.made(&making.of, began, making.foretold);
                }
                None => {
                    let Some(of) = planned.forecasts.next(self.now) else {
                        return;
                    };
                    planned.making = Some(Making {
                        foretold: self.estimator.foretold(&of),
                        ready: began + self.reaction.forecasting,
                        of,
                    });
                }
            }
        }
    }

    /// Whether a build runs or starts.
    pub(super) fn runs_builds(&self, admitted: &[QueueEntryId]) -> bool {
        (self.work.iter().filter(|work| work.build()))
            .any(|work| work.holds_room() || admitted.contains(&work.arrival.id))
    }

    /// Whether the likely demand of a waiting build fits in the memory left.
    pub(super) fn fits_a_build(&self) -> bool {
        let taken = self.in_use() + self.outside.margin(self.now);
        let left = self.memory.work.saturating_sub(taken);
        (self.work.iter().filter(|work| work.build()))
            .filter(|work| work.admissible() && !work.resuming() && !work.pooled)
            .any(|work| self.likely(work) <= left)
    }

    /// The most memory `work` is likely to hold at any time.
    fn likely(&self, work: &Work) -> u64 {
        let outlook = (self.estimator.forecast(&work.arrival)).map(|forecast| forecast.outlook());
        let foretold = outlook.and_then(|outlook| Foretold::before_start(&outlook));
        let foreseen = work.planned(foretold).foreseen(self.assumed());
        foreseen.need.demand.memory.likely.highest()
    }

    fn booked(&self, work: &Work, after: Duration) -> HeldBy {
        let (needed, left) = self.short_of(work);
        HeldBy::Booked {
            needed,
            left,
            at: Some(self.now + after),
            whole_machine: false,
        }
    }

    fn held(&self, work: &Work) -> HeldBy {
        let (needed, left) = self.short_of(work);
        HeldBy::Memory {
            needed,
            left,
            whole_machine: false,
        }
    }

    /// The bytes `work` needs, and those left for it.
    fn short_of(&self, work: &Work) -> (u64, u64) {
        let needed = work.expected().unwrap_or(self.assumed());
        (needed, self.memory.work.saturating_sub(self.in_use()))
    }
}
