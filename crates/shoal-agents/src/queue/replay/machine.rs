//! The simulated machine a replay runs: the work that waits and runs, and
//! one admission pass per step through the daemon's own ranking and
//! admission.
use std::collections::HashMap;
use std::time::Duration;

use shoal_ids::{queue_entry_ids::QueueEntryId, space_ids::SpaceId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::{
    scheduler::Scheduler,
    snapshot::{self, Snapshot, Space, Steps},
    stopping::{self, Running, RunningRun, StopOrder},
};

use super::report::Tallies;
use super::{Arrival, Report, band, ranked, reason};
use crate::capacity::{self, Activity, HostSample, JobCost, MemoryState};
use crate::config::overload::Overload;
use crate::queue::dispatch::PAUSE_LIMIT;
use crate::queue::limits::{self, Admission, JobLimits, Limits, Waiting, Wake};
use crate::queue::target::{CommandHold, Giver, Giving, give_back};
use crate::queue::waits::{WaitKind, WaitReason};

/// Where a piece of work stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// It has yet to arrive.
    Ahead,
    /// It waits since `since`, a paused command with the time it has `left`.
    Waiting {
        since: UnixTime,
        left: Option<Duration>,
    },
    /// It runs since `since`, until `ends` where it ends.
    Running {
        since: UnixTime,
        ends: Option<UnixTime>,
    },
    Done,
}

/// A piece of recorded work and where it stands.
#[derive(Debug, Clone)]
struct Work {
    arrival: Arrival,
    state: State,
    /// Whether it has started, which a later pause or stop leaves as it is.
    started: bool,
}

impl Work {
    /// Whether it starts an agent, which holds memory as long as it runs.
    fn agent(&self) -> bool {
        matches!(
            self.arrival.kind,
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review
        )
    }

    /// Whether it is a command or seed build, which admission measures.
    fn measured(&self) -> bool {
        matches!(self.arrival.kind, WaitKind::Command | WaitKind::SeedBuild)
    }

    fn waiting(&self) -> bool {
        matches!(self.state, State::Waiting { .. })
    }

    /// Whether it waits as a paused command's resume.
    fn resuming(&self) -> bool {
        matches!(self.state, State::Waiting { left: Some(_), .. })
    }

    /// How long it has run at `now`, while it runs.
    fn running_for(&self, now: UnixTime) -> Option<Duration> {
        match self.state {
            State::Running { since, .. } => Some(now.duration_since(since)),
            _ => None,
        }
    }

    /// What it does to measured memory at `now`, as the daemon counts its
    /// slot or its run; none for a light agent, which holds no slot.
    fn activity(&self, now: UnixTime) -> Option<Activity> {
        let age = self.running_for(now)?;
        let arrival = &self.arrival;
        Some(match arrival.kind {
            _ if arrival.light => return None,
            WaitKind::Launch | WaitKind::Restore => Activity::Running {
                age,
                memory: Some(arrival.peak),
            },
            WaitKind::Review => Activity::Running { age, memory: None },
            WaitKind::Job => Activity::Job {
                age,
                cost: JobCost {
                    memory: Some(arrival.estimate),
                },
                memory: Some(arrival.peak),
            },
            WaitKind::Command | WaitKind::SeedBuild => Activity::Measured {
                expected: arrival.estimate,
                using: arrival.peak,
            },
        })
    }

    /// What admission weighs it as while it waits.
    fn weighed(&self) -> limits::Work {
        let arrival = &self.arrival;
        match arrival.kind {
            WaitKind::Launch => limits::Work::Launch { at_once: false },
            WaitKind::Restore => limits::Work::Restore {
                holds_slot: false,
                wake: Wake::Slot,
            },
            WaitKind::Job => limits::Work::Job {
                cost: JobCost {
                    memory: Some(arrival.estimate),
                },
            },
            WaitKind::Review => limits::Work::OneShot { after_stop: false },
            WaitKind::Command | WaitKind::SeedBuild => limits::Work::Measured {
                expected: arrival.estimate,
                after_stop: false,
            },
        }
    }

    /// What it is as the ranking reads it.
    fn ranked_work(&self) -> snapshot::Work {
        let space = self.arrival.space.clone();
        match (self.arrival.kind, space) {
            (WaitKind::Restore, Some(space)) => snapshot::Work::Restore { space },
            (WaitKind::Launch | WaitKind::Restore, space) => snapshot::Work::Launch { space },
            (WaitKind::Job, space) => snapshot::Work::Job {
                tier: self.arrival.tier,
                spaces: space.into_iter().collect(),
            },
            (WaitKind::Review | WaitKind::Command, space) => snapshot::Work::OneShot { space },
            (WaitKind::SeedBuild, _) => snapshot::Work::SeedBuild,
        }
    }
}

/// The work of a replay and the memory it runs in, at one moment.
pub(super) struct Machine {
    pub(super) now: UnixTime,
    memory: u64,
    /// In the order it arrives.
    work: Vec<Work>,
    /// The index of the next work to arrive.
    next: usize,
    /// The spaces of the work that has arrived, as its latest arrival
    /// describes each.
    spaces: HashMap<SpaceId, Space>,
    tallies: Tallies,
}

/// What one admission pass decided.
struct Pass {
    admission: Admission,
}

impl Machine {
    pub(super) fn new(memory: u64, arrivals: Vec<Arrival>, start: UnixTime) -> Self {
        let work = (arrivals.into_iter())
            .map(|arrival| Work {
                arrival,
                state: State::Ahead,
                started: false,
            })
            .collect();
        Self {
            now: start,
            memory,
            work,
            next: 0,
            spaces: HashMap::new(),
            tallies: Tallies::new(start),
        }
    }

    /// Whether nothing is left to happen: all work arrived, none waits, and
    /// what runs runs until the replay ends.
    pub(super) fn settled(&self) -> bool {
        self.next == self.work.len()
            && (self.work.iter()).all(|work| match work.state {
                State::Waiting { .. } => false,
                State::Running { ends, .. } => ends.is_none(),
                State::Ahead | State::Done => true,
            })
    }

    /// One admission pass, then `step` of simulated time.
    pub(super) fn step(&mut self, scheduler: &dyn Scheduler, step: Duration) {
        self.arrive();
        self.finish();
        self.end_long_pauses();
        let pass = self.pass(scheduler);
        self.account(&pass, step);
        self.apply(pass);
        self.now = self.now + step;
    }

    pub(super) fn report(self) -> Report {
        let unstarted = (self.work.iter()).filter(|work| !work.started).count();
        self.tallies.report(self.now, unstarted)
    }

    /// Let the work whose time has come join the queue.
    fn arrive(&mut self) {
        while let Some(work) = self.work.get_mut(self.next) {
            if work.arrival.at > self.now {
                break;
            }
            work.state = State::Waiting {
                since: work.arrival.at,
                left: None,
            };
            if let (Some(space), false) = (&work.arrival.space, work.arrival.kind == WaitKind::Job)
            {
                let described = describe(&work.arrival);
                let space = space.clone();
                (self.spaces.entry(space))
                    .and_modify(|known| {
                        known.priority = described.priority;
                        known.tier = described.tier;
                    })
                    .or_insert(described);
            }
            self.next += 1;
        }
    }

    /// End the runs whose time has come.
    fn finish(&mut self) {
        for work in &mut self.work {
            if let State::Running {
                ends: Some(ends), ..
            } = work.state
                && ends <= self.now
            {
                work.state = State::Done;
                self.tallies.finished += 1;
            }
        }
    }

    /// Stop each command paused for longer than the daemon lets a pause
    /// last; it runs again from its start once it fits.
    fn end_long_pauses(&mut self) {
        for work in &mut self.work {
            if let State::Waiting {
                since,
                left: Some(_),
            } = work.state
                && since + PAUSE_LIMIT <= self.now
            {
                work.state = State::Waiting {
                    since: self.now,
                    left: None,
                };
                self.tallies.stops += 1;
            }
        }
    }

    /// One admission pass over the waiting work, ranked by `scheduler`.
    fn pass(&self, scheduler: &dyn Scheduler) -> Pass {
        let snapshot = self.snapshot();
        let (order, ranks) = ranked(scheduler, &snapshot);
        let by_id: HashMap<&QueueEntryId, &Work> = (self.work.iter())
            .filter(|work| work.waiting())
            .map(|work| (&work.arrival.id, work))
            .collect();
        let waiting: Vec<Waiting> = (order.iter())
            .filter_map(|id| {
                let work = by_id.get(id)?;
                Some(Waiting {
                    id: id.clone(),
                    repository: None,
                    work: work.weighed(),
                    light: work.arrival.light,
                    band: band(ranks.get(id)),
                })
            })
            .collect();
        let limits = self.limits(&scheduler.stop_order(&snapshot));
        let heavy = (self.work.iter())
            .filter(|work| work.agent() && !work.arrival.light)
            .filter(|work| matches!(work.state, State::Running { .. }))
            .count();
        let admission = limits::admit(&vec![None; heavy], &waiting, &limits, true);
        Pass { admission }
    }

    /// What the ranking reads: the waiting work, the spaces and the running
    /// commands, which the stop order reads.
    fn snapshot(&self) -> Snapshot {
        let entries = (self.work.iter().enumerate())
            .filter_map(|(arrival, work)| {
                let State::Waiting { since, left } = work.state else {
                    return None;
                };
                Some(snapshot::Entry {
                    id: work.arrival.id.clone(),
                    name: work.arrival.id.to_string(),
                    priority: Some(work.arrival.priority),
                    work: work.ranked_work(),
                    // A paused command does not rise with waiting.
                    queued_at: if left.is_some() { self.now } else { since },
                    arrival,
                    prompt_cache_until: None,
                    repository: None,
                    areas: Vec::new(),
                    // The replay runs one machine's recorded work.
                    scarcity: snapshot::PINNED,
                })
            })
            .collect();
        let runs = (self.work.iter())
            .filter(|work| work.measured())
            .filter_map(|work| {
                Some(RunningRun {
                    id: work.arrival.id.clone(),
                    space: (work.arrival.kind == WaitKind::Command)
                        .then(|| work.arrival.space.clone())
                        .flatten(),
                    running_for: work.running_for(self.now)?,
                    paused: false,
                })
            })
            .collect();
        Snapshot {
            entries,
            spaces: self.spaces.clone(),
            now: self.now,
            running: Running {
                runs,
                ..Running::default()
            },
            ..Snapshot::default()
        }
    }

    /// The limits of a dynamic machine whose reading is what the running
    /// work holds, with the commands that give memory back in `stops`'
    /// order.
    fn limits(&self, stops: &StopOrder) -> Limits {
        let activities: Vec<Activity> = (self.work.iter())
            .filter_map(|work| work.activity(self.now))
            .collect();
        let used = self.used();
        let sample = HostSample {
            memory: match used <= self.memory {
                true => MemoryState::Healthy,
                false => MemoryState::Unhealthy,
            },
            memory_room: Some(self.memory.saturating_sub(used)),
            disk_free: Some(u64::MAX),
        };
        let overload = Overload::default();
        let counted = || capacity::Agents::count(activities.iter().copied());
        let room = capacity::room(sample, counted(), &overload);
        let running = |kind: fn(&Work) -> bool| {
            (self.work.iter())
                .filter(|work| kind(work) && work.running_for(self.now).is_some())
                .count()
        };
        Limits {
            room: Some(room.clone()),
            measured: Some(capacity::measured_room(sample, counted(), &overload)),
            oneshots: running(|work| {
                matches!(work.arrival.kind, WaitKind::Review) || work.measured()
            }),
            jobs: JobLimits {
                running: running(|work| work.arrival.kind == WaitKind::Job) as u32,
                room: Some(room),
                ..JobLimits::default()
            },
            givers: self.givers(stops),
            budget: capacity::budget(sample, counted(), &overload),
            ..Limits::default()
        }
    }

    /// The running commands, in `stops`' order, each with what it holds and
    /// has yet to use, which give their memory back to higher-ranked work.
    fn givers(&self, stops: &StopOrder) -> Vec<Giver> {
        (stops.stops().iter())
            .filter_map(|stop| {
                let (Some(band), stopping::Work::Run(id), Some(_)) =
                    (stop.band, &stop.work, &stop.space)
                else {
                    return None;
                };
                let work = self.work.iter().find(|work| work.arrival.id == *id)?;
                Some(Giver {
                    work: Giving::Run(id.clone()),
                    band,
                    cost: work.arrival.estimate.max(work.arrival.peak),
                })
            })
            .collect()
    }

    /// The memory the running work holds.
    fn used(&self) -> u64 {
        (self.work.iter())
            .filter(|work| matches!(work.state, State::Running { .. }))
            .map(|work| work.arrival.peak)
            .fold(0, u64::saturating_add)
    }

    /// Count what held back each waiting entry over `step`, and the memory
    /// left free while any waited for memory.
    fn account(&mut self, pass: &Pass, step: Duration) {
        let held = &pass.admission.held;
        let admitted = &pass.admission.admitted;
        let mut memory_waits = false;
        for work in (self.work.iter()).filter(|work| work.waiting() && !work.resuming()) {
            let id = &work.arrival.id;
            if admitted.contains(id) {
                continue;
            }
            let reason = reason(held.get(id));
            memory_waits |= reason == WaitReason::Memory;
            self.tallies.held(reason, step);
        }
        if memory_waits {
            let free = self.memory.saturating_sub(self.used());
            self.tallies.idle(free, step);
        }
    }

    /// Start the work `pass` admitted, and have the commands it displaced
    /// give their memory back, each pausing, since the replay's swap takes
    /// every pause.
    fn apply(&mut self, pass: Pass) {
        let Admission {
            admitted,
            displaced,
            claimants,
            ..
        } = pass.admission;
        for id in &admitted {
            self.start(id);
        }
        let holds: HashMap<QueueEntryId, CommandHold> = (displaced.iter())
            .filter_map(|giver| match &giver.work {
                Giving::Run(id) => Some((id.clone(), self.hold(id)?)),
                Giving::Agent(_) => None,
            })
            .collect();
        let plan = give_back(&displaced, &holds, u64::MAX, &claimants);
        for id in plan.pauses {
            self.pause(&id);
        }
        for id in plan.stops {
            self.stop(&id);
        }
    }

    /// What the running command `id` holds, which a pause pushes to swap.
    fn hold(&self, id: &QueueEntryId) -> Option<CommandHold> {
        let work = self.work.iter().find(|work| work.arrival.id == *id)?;
        work.running_for(self.now)?;
        Some(CommandHold {
            resident: work.arrival.peak,
            pausable: true,
        })
    }

    fn find(&mut self, id: &QueueEntryId) -> Option<&mut Work> {
        self.work.iter_mut().find(|work| work.arrival.id == *id)
    }

    /// Start the waiting work `id`, or resume it where a pause left it.
    fn start(&mut self, id: &QueueEntryId) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        let State::Waiting { since, left } = work.state else {
            return;
        };
        let runs_for = left.or(work.arrival.runs_for);
        work.state = State::Running {
            since: now,
            ends: runs_for.map(|runs_for| now + runs_for),
        };
        if work.started {
            return;
        }
        work.started = true;
        let waited = (
            work.arrival.tier,
            work.arrival.kind,
            now.duration_since(since),
        );
        self.tallies.waited(waited);
    }

    /// Pause the running command `id`, keeping what it has left to run.
    fn pause(&mut self, id: &QueueEntryId) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        let State::Running { ends, .. } = work.state else {
            return;
        };
        work.state = State::Waiting {
            since: now,
            left: Some(ends.map_or(Duration::ZERO, |ends| ends.duration_since(now))),
        };
        self.tallies.pauses += 1;
    }

    /// Stop the running command `id`, which runs again from its start.
    fn stop(&mut self, id: &QueueEntryId) {
        let now = self.now;
        let Some(work) = self.find(id) else {
            return;
        };
        work.state = State::Waiting {
            since: now,
            left: None,
        };
        self.tallies.stops += 1;
    }
}

/// The space `arrival` runs in, as the ranking reads it.
fn describe(arrival: &Arrival) -> Space {
    Space {
        label: arrival
            .space
            .as_ref()
            .map_or_else(String::new, ToString::to_string),
        priority: Some(arrival.priority),
        tier: arrival.tier,
        steps: Steps::default(),
        created_at: arrival.at,
    }
}
