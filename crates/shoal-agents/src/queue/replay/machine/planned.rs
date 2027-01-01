//! Admission by [`shoal_schedule::plan`]: builds start where their forecasts
//! place them, in the ranking's order, and displace nothing. Agents start as
//! under the daemon's admission.
use std::{
    collections::{HashMap, HashSet},
    time::Duration,
};

use shoal_curves::{Band, Demand, PROFILE_STEP, Profile};
use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    plan::{self, Agents, Change, HeldUp, Kind, Need, Place, Room, Shared, plan},
    scheduler::Scheduler,
};

use super::{Machine, Pass, State, Work};
use crate::model::HeldBy;
use crate::queue::foretold::{Forecasts, Foretold, RunOf};
use crate::queue::waits::WaitKind;

/// What planned starts carry from one pass to the next.
#[derive(Debug, Default)]
pub(super) struct Planned {
    forecasts: Forecasts,
    making: Option<Making>,
    /// What each build was forecast to need as it started.
    started: HashMap<QueueEntryId, Need>,
    held_up: HashMap<QueueEntryId, HeldUp>,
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

/// A build's need, and whether nothing foretells it.
#[derive(Debug, Clone)]
struct Foreseen {
    need: Need,
    unfamiliar: bool,
}

impl Foreseen {
    fn flat(bytes: u64, lasts: Option<Duration>) -> Need {
        let profile = Profile::flat(bytes);
        Need {
            demand: Demand {
                memory: Band {
                    likely: profile.clone(),
                    high: profile,
                },
                millicores: None,
            },
            lasts,
            change: None,
        }
    }
}

/// The waiting builds as the plan placed them.
struct Placed<'a> {
    places: Vec<(&'a Work, plan::Waiting, Place)>,
    /// The jobs that only the CPU holds back.
    refused: HashMap<QueueEntryId, HeldBy>,
}

impl Work {
    fn build(&self) -> bool {
        self.measured() || self.arrival.kind == WaitKind::Job
    }

    /// What is left of its run as its own course so far foretells it.
    fn rest_foretold(&self) -> Option<Foretold> {
        let outlook = self.followed.as_ref()?.outlook()?;
        Foretold::at(&outlook, self.jobs())
    }

    /// What it needs from now on: `need`, or without a forecast what its
    /// estimate says, which tells how much but not how long.
    fn foreseen(&self, need: Option<Need>, assumed: u64) -> Foreseen {
        if let Some(need) = need {
            return Foreseen {
                need,
                unfamiliar: false,
            };
        }
        let expected = self.expected().unwrap_or(assumed).max(self.holds_now());
        Foreseen {
            need: Foreseen::flat(expected, None),
            unfamiliar: true,
        }
    }

    fn foretold(&self, forecasts: &Forecasts) -> Option<Foretold> {
        let known = forecasts.known(self.arrival.run.as_ref()?);
        known.foretold().cloned()
    }

    /// The command, job or seed build it runs, by its repository and key.
    fn command(&self) -> Option<(&RepositoryId, &RunKey)> {
        (self.arrival.run.as_ref()).map(|run| (&run.repository, &run.key))
    }

    /// Whether it runs, or is about to as one of `starting` or otherwise.
    fn taking_room(&self, starting: &HashSet<&QueueEntryId>) -> bool {
        self.running() || self.claims_job() || starting.contains(&self.arrival.id)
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
        let builds = self.eligible(&order, Work::build);
        let eligible: HashSet<&QueueEntryId> = builds.iter().map(|work| &work.arrival.id).collect();
        for (id, held_up) in &mut planned.held_up {
            if !eligible.contains(id) {
                held_up.interrupted();
            }
        }
        if builds.is_empty() {
            return pass;
        }
        let waiting: Vec<plan::Waiting> = (builds.iter())
            .map(|work| self.waiting(work, planned))
            .collect();
        let starting: HashSet<&QueueEntryId> = pass.admission.admitted.iter().collect();
        let running = self.planned_running(&starting, planned);
        let room = Room {
            shared: self.shared_misses(&planned.started),
            ..self.planned_room(&starting)
        };
        let waits: Vec<(&Work, plan::Waiting)> = (builds.into_iter().zip(waiting))
            .map(|(work, entry)| {
                let need = self.of_command(work, entry.need);
                (work, plan::Waiting { need, ..entry })
            })
            .collect();
        let placed = self.placed((room, &running), waits);
        pass.admission.held.extend(placed.refused);
        for (work, entry, place) in placed.places {
            let id = work.arrival.id.clone();
            let fits = match place {
                Place::Start if self.may_start(work) => Ok(()),
                Place::Start => Err(self.held(work)),
                Place::Booked { after, .. } => {
                    if let Some(held_up) = planned.held_up.get_mut(&id) {
                        held_up.booked(self.now + after);
                    }
                    Err(self.booked(work, after))
                }
                Place::Unmeasured { .. } | Place::Unbooked(_) => Err(self.held(work)),
            };
            match fits {
                Ok(()) => {
                    if !work.paused() {
                        match entry.unfamiliar {
                            true => planned.started.remove(&id),
                            false => planned.started.insert(id.clone(), entry.need),
                        };
                    }
                    pass.admission.admitted.push(id);
                }
                Err(held) => drop(pass.admission.held.insert(id, held)),
            }
        }
        pass
    }

    /// Work that was stopped waits until the memory in use has recovered.
    fn may_start(&self, work: &Work) -> bool {
        !work.after_stop || self.in_use() <= self.memory.work
    }

    /// Where the plan places `waits`. A job that the CPU holds back leaves its
    /// room to the others.
    fn placed<'a>(
        &self,
        (room, running): (Room, &[plan::Running]),
        mut waits: Vec<(&'a Work, plan::Waiting)>,
    ) -> Placed<'a> {
        let mut refused = HashMap::new();
        loop {
            let entries: Vec<plan::Waiting> =
                waits.iter().map(|(_, entry)| entry.clone()).collect();
            let places = plan(room, running, &entries);
            let starting = (waits.iter().zip(&places))
                .filter(|(_, place)| matches!(place, Place::Start))
                .map(|((work, _), _)| *work)
                .filter(|work| self.may_start(work));
            let more = self.refused_jobs(starting);
            if more.is_empty() {
                let places = (waits.into_iter().zip(places))
                    .map(|((work, entry), place)| (work, entry, place))
                    .collect();
                return Placed { places, refused };
            }
            waits.retain(|(work, _)| !more.contains_key(&work.arrival.id));
            refused.extend(more);
        }
    }

    /// The jobs among `starting` that the CPU holds back.
    fn refused_jobs<'a>(
        &self,
        starting: impl Iterator<Item = &'a Work>,
    ) -> HashMap<QueueEntryId, HeldBy> {
        let cpu = self.cores.reading(&self.settings.overload);
        let job = |work: &&Work| work.arrival.kind == WaitKind::Job;
        let mut jobs = (self.work.iter().filter(job))
            .filter(|work| work.running() || work.claims_job())
            .count() as u32;
        (starting.filter(job))
            .filter_map(|work| match cpu.fits_job(jobs) {
                Ok(()) => {
                    jobs += 1;
                    None
                }
                Err(held) => Some((work.arrival.id.clone(), held)),
            })
            .collect()
    }

    /// The machine beside its agents, those this pass is `starting` included.
    fn planned_room(&self, starting: &HashSet<&QueueEntryId>) -> Room {
        let agents = self.work.iter().filter(|work| work.agent());
        let (running, starts): (Vec<&Work>, Vec<&Work>) = (agents)
            .filter(|work| work.taking_room(starting))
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
            free: (self.memory.work).saturating_sub(self.in_use() + about_to_hold),
            agents: Agents {
                memory: held + about_to_hold,
                millicores: 0,
            },
            shared: Shared::default(),
        }
    }

    /// `need` as one of the runs of the command, job or seed build of `work`,
    /// which may all miss together. The replay knows no commits.
    fn of_command(&self, work: &Work, need: Need) -> Need {
        let own = work.command();
        let first =
            own.and_then(|own| (self.work.iter()).position(|other| other.command() == Some(own)));
        let change = first
            .and_then(|first| u32::try_from(first).ok())
            .map(Change);
        Need { change, ..need }
    }

    /// How far the running builds miss the forecasts they started with
    /// together.
    fn shared_misses(&self, started: &HashMap<QueueEntryId, Need>) -> Shared {
        let running = self.work.iter().filter(|work| work.running());
        let misses = running.filter_map(|work| {
            let memory = &started.get(&work.arrival.id)?.demand.memory;
            let step = (work.ran.as_secs() / PROFILE_STEP.as_secs()) as usize;
            let (likely, high) = (memory.likely.at(step), memory.high.at(step));
            let over = i128::from(work.holds_now()) - i128::from(likely);
            Some((over, u128::from(high.saturating_sub(likely))))
        });
        let (over, room) = misses.fold((0, 0), |sum, miss| (sum.0 + miss.0, sum.1 + miss.1));
        Shared::shown_by(over, room)
    }

    /// What a build that nothing foretells counts at.
    fn assumed(&self) -> u64 {
        self.memory.work / 4
    }

    /// The builds that run or are about to. One without readings counts as
    /// it did while it waited.
    pub(super) fn planned_running(
        &self,
        starting: &HashSet<&QueueEntryId>,
        planned: &Planned,
    ) -> Vec<plan::Running> {
        let builds = self.work.iter().filter(|work| !work.agent());
        (builds.filter(|work| work.taking_room(starting)))
            .map(|work| {
                let foretold = match work.running() {
                    true => work.rest_foretold(),
                    false => work.foretold(&planned.forecasts),
                };
                let need = foretold.map(|foretold| foretold.need);
                let foreseen = work.foreseen(need, self.assumed());
                plan::Running {
                    need: self.of_command(work, foreseen.need),
                    kind: match foreseen.unfamiliar {
                        true => Kind::Unfamiliar,
                        false => Kind::Build,
                    },
                    started: match work.state {
                        State::Running { since, .. } => since,
                        _ => self.now,
                    },
                }
            })
            .collect()
    }

    pub(super) fn waiting(&self, work: &Work, planned: &mut Planned) -> plan::Waiting {
        let foretold = match work.paused() {
            true => work.rest_foretold(),
            false => work.foretold(&planned.forecasts),
        };
        let takes = foretold.as_ref().and_then(|foretold| foretold.takes);
        let held_up = (planned.held_up)
            .entry(work.arrival.id.clone())
            .or_default();
        let overdue_since = held_up.found(self.now, takes);
        let late = held_up.late(self.now);
        let foreseen = work.foreseen(foretold.map(|foretold| foretold.need), self.assumed());
        plan::Waiting {
            need: held_up.plans(foreseen.need),
            grown: held_up.grown(),
            unfamiliar: foreseen.unfamiliar,
            overdue_since,
            late,
            cleared: work.after_stop,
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
        let starts = |work: &Work| work.claims_job() || admitted.contains(&work.arrival.id);
        (self.work.iter().filter(|work| work.build())).any(|work| work.running() || starts(work))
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
        let need = outlook.and_then(|outlook| Foretold::before_start(&outlook));
        let foreseen = work.foreseen(need.map(|foretold| foretold.need), self.assumed());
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
