//! Starts builds where [`shoal_schedule::plan`] places them by their
//! forecasts, in the queue's order, and displaces nothing for them.
//! `docs/design/queue.md` gives the rules under Planned starts.
use std::collections::{HashMap, HashSet};
use std::time::Duration;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_curves::{Band, Demand, PROFILE_STEP, Profile};
use shoal_daemon_base::run_usage::RunKey;
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId};
use shoal_protocol::time::UnixTime;
use shoal_schedule::plan::{
    self, Change, HeldUp, Kind, Need, Place, Room, Shared, TimeHeldUp, plan,
};

use super::foretold::Foretold;
use crate::model::HeldBy;

/// What planned starts carry from one pass to the next.
#[derive(Debug, Default)]
pub struct PlannedStarts {
    /// What each build was forecast to need as it started.
    started: HashMap<RequestKey, Need>,
    held_up: HashMap<RequestKey, HeldUp>,
    /// What the store has of `held_up`.
    stored: HashMap<RequestKey, TimeHeldUp>,
    /// Those the store had as the daemon started that haven't asked again.
    awaited: Option<Awaited>,
}

#[derive(Debug)]
struct Awaited {
    requests: HashSet<RequestKey>,
    until: UnixTime,
}

/// How long after a restart waiting work may take to ask again. A command
/// does so within a minute, a warming once its repository is looked at.
const ASKS_AGAIN: Duration = Duration::from_secs(10 * 60);

/// Held-up time that a crash may cost a build.
const STORED_EVERY: Duration = Duration::from_secs(60);

/// What the store is to have of a request, none to have nothing.
pub type ToStore = (RequestKey, Option<TimeHeldUp>);

/// What a build was asked for as, which stays the same where its queue entry
/// doesn't: a pooled job gets a new one once its machine is granted it.
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize, JsonSchema)]
pub struct RequestKey(pub String);

#[derive(Debug, Clone)]
pub struct Conditions {
    pub now: UnixTime,
    /// The pass works out what the running builds share itself.
    pub room: Room,
    /// What a build counts at that has neither a forecast nor an estimate.
    pub assumed: u64,
}

#[derive(Debug, Clone)]
pub struct Build {
    pub id: QueueEntryId,
    pub request: RequestKey,
    /// The command, job or seed build it is a run of.
    pub of: Option<(RepositoryId, RunKey)>,
    /// What it needs from now on.
    pub foretold: Option<Foretold>,
    /// The bytes it counts at without a forecast, where an estimate says.
    pub estimate: Option<u64>,
    pub holds: u64,
}

/// A build that holds its room, which one about to start does too.
#[derive(Debug, Clone)]
pub struct RunningBuild {
    pub build: Build,
    /// None for one about to start.
    pub runs: Option<Runs>,
}

#[derive(Debug, Clone, Copy)]
pub struct Runs {
    pub since: UnixTime,
    /// How long it ran, without its pauses.
    pub for_: Duration,
}

#[derive(Debug, Clone)]
pub struct WaitingBuild {
    pub build: Build,
    pub paused: bool,
    pub after_stop: bool,
    /// Whether it may start wherever it is placed. One that waits for the
    /// machine to recover keeps its room all the same.
    pub ready: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Outcome {
    Starts,
    Waits(Place),
    /// Another limit than memory holds it back, and its room goes to others.
    Refused(HeldBy),
}

/// A build's need, and whether nothing foretells it.
#[derive(Debug, Clone)]
pub struct Foreseen {
    pub need: Need,
    pub unfamiliar: bool,
}

impl Build {
    /// What it needs from now on. Without a forecast that is what its estimate
    /// says, which tells how much but not how long.
    pub fn foreseen(&self, assumed: u64) -> Foreseen {
        if let Some(foretold) = &self.foretold {
            return Foreseen {
                need: foretold.need.clone(),
                unfamiliar: false,
            };
        }
        let profile = Profile::flat(self.estimate.unwrap_or(assumed).max(self.holds));
        let memory = Band {
            likely: profile.clone(),
            high: profile,
        };
        Foreseen {
            need: Need {
                demand: Demand {
                    memory,
                    millicores: None,
                },
                lasts: None,
                change: None,
            },
            unfamiliar: true,
        }
    }
}

impl PlannedStarts {
    /// Go on from what the store had as the daemon started at `now`.
    pub fn restored(stored: HashMap<RequestKey, TimeHeldUp>, now: UnixTime) -> Self {
        Self {
            started: HashMap::new(),
            held_up: (stored.iter())
                .map(|(request, time)| (request.clone(), HeldUp::from(*time)))
                .collect(),
            awaited: Some(Awaited {
                requests: stored.keys().cloned().collect(),
                until: now + ASKS_AGAIN,
            }),
            stored,
        }
    }

    /// What to store before the next pass, so that no restart gives a build a
    /// later due time than one that was acted on.
    pub fn to_store(&self) -> Vec<ToStore> {
        let changed = (self.held_up.iter()).filter_map(|(request, held_up)| {
            let (time, stored) = (held_up.time(), self.stored.get(request));
            let before = stored.copied().unwrap_or_default();
            let moved = (time.overdue_since, time.due) != (before.overdue_since, before.due);
            let later = time.total >= before.total + STORED_EVERY;
            (moved || later).then(|| (request.clone(), Some(time)))
        });
        let gone = (self.stored.keys()).filter(|request| !self.held_up.contains_key(request));
        changed
            .chain(gone.map(|request| (request.clone(), None)))
            .collect()
    }

    /// The store has these of [`to_store`](Self::to_store) now.
    pub fn stored(&mut self, stored: Vec<ToStore>) {
        for (request, time) in stored {
            match time {
                Some(time) => drop(self.stored.insert(request, time)),
                None => drop(self.stored.remove(&request)),
            }
        }
    }

    /// Forget all but `present`: every build that is queued, whatever holds it
    /// back, or runs. One that may still ask again after a restart is kept too.
    pub fn keep(&mut self, present: &HashSet<RequestKey>, now: UnixTime) {
        self.awaited = (self.awaited.take()).filter(|awaited| now < awaited.until);
        if let Some(awaited) = &mut self.awaited {
            awaited
                .requests
                .retain(|request| !present.contains(request));
        }
        let awaited = self.awaited.as_ref().map(|awaited| &awaited.requests);
        let present = |request: &RequestKey| {
            present.contains(request) || awaited.is_some_and(|awaited| awaited.contains(request))
        };
        self.started.retain(|request, _| present(request));
        self.held_up.retain(|request, _| present(request));
    }

    /// What becomes of each of `waiting`, in the queue's order. `refused` names
    /// those of some builds about to start that another limit holds back.
    pub fn pass(
        &mut self,
        conditions: &Conditions,
        running: &[RunningBuild],
        waiting: &[WaitingBuild],
        refused: impl Fn(&[&QueueEntryId]) -> HashMap<QueueEntryId, HeldBy>,
    ) -> Vec<(QueueEntryId, Outcome)> {
        self.interrupt_others(waiting);
        if waiting.is_empty() {
            return Vec::new();
        }
        let changes = Changes::of(running, waiting);
        let room = Room {
            shared: self.shared_misses(running),
            ..conditions.room
        };
        let runs: Vec<plan::Running> = (running.iter())
            .map(|run| planned_run(run, conditions, &changes))
            .collect();
        let entries: Vec<plan::Waiting> = (waiting.iter())
            .map(|entry| self.planned_entry(entry, conditions, &changes))
            .collect();
        let outcomes = placed((room, &runs), (waiting, &entries), refused);
        (waiting.iter().zip(entries).zip(outcomes))
            .map(|((waiting, entry), outcome)| {
                self.settle(waiting, entry, &outcome, conditions.now);
                (waiting.build.id.clone(), outcome)
            })
            .collect()
    }

    /// Time in which a build couldn't start anyway doesn't hold it up. One that
    /// may still ask again after a restart keeps its due time until it does.
    fn interrupt_others(&mut self, waiting: &[WaitingBuild]) {
        let eligible: HashSet<&RequestKey> =
            (waiting.iter().map(|entry| &entry.build.request)).collect();
        let awaited = self.awaited.as_ref().map(|awaited| &awaited.requests);
        for (request, held_up) in &mut self.held_up {
            let awaited = awaited.is_some_and(|awaited| awaited.contains(request));
            if !awaited && !eligible.contains(request) {
                held_up.interrupted();
            }
        }
    }

    fn planned_entry(
        &mut self,
        waiting: &WaitingBuild,
        conditions: &Conditions,
        changes: &Changes,
    ) -> plan::Waiting {
        let build = &waiting.build;
        let takes = build.foretold.as_ref().and_then(|foretold| foretold.takes);
        let held_up = self.held_up.entry(build.request.clone()).or_default();
        let overdue_since = held_up.found(conditions.now, takes);
        let late = held_up.late(conditions.now);
        let foreseen = build.foreseen(conditions.assumed);
        let need = held_up.plans(foreseen.need);
        plan::Waiting {
            need: changes.mark(build, need),
            grown: held_up.grown(),
            unfamiliar: foreseen.unfamiliar,
            overdue_since,
            late,
            cleared: waiting.after_stop,
        }
    }

    fn settle(
        &mut self,
        waiting: &WaitingBuild,
        entry: plan::Waiting,
        outcome: &Outcome,
        now: UnixTime,
    ) {
        let request = &waiting.build.request;
        match outcome {
            // A paused one goes on by the forecast it started with.
            Outcome::Starts if waiting.paused => {}
            Outcome::Starts if entry.unfamiliar => drop(self.started.remove(request)),
            Outcome::Starts => drop(self.started.insert(request.clone(), entry.need)),
            Outcome::Waits(Place::Booked { after, .. }) => {
                if let Some(held_up) = self.held_up.get_mut(request) {
                    held_up.booked(now + *after);
                }
            }
            Outcome::Waits(_) | Outcome::Refused(_) => {}
        }
    }

    /// How far the running builds miss the forecasts they started with
    /// together.
    fn shared_misses(&self, running: &[RunningBuild]) -> Shared {
        let misses = running.iter().filter_map(|run| {
            let memory = &self.started.get(&run.build.request)?.demand.memory;
            let step = (run.runs?.for_.as_secs() / PROFILE_STEP.as_secs()) as usize;
            let (likely, high) = (memory.likely.at(step), memory.high.at(step));
            let over = i128::from(run.build.holds) - i128::from(likely);
            Some((over, u128::from(high.saturating_sub(likely))))
        });
        let (over, room) = misses.fold((0, 0), |sum, miss| (sum.0 + miss.0, sum.1 + miss.1));
        Shared::shown_by(over, room)
    }
}

/// Tells the runs of one command, job or seed build, which may all miss
/// together, from others. No commits are known here.
struct Changes(HashMap<(RepositoryId, RunKey), Change>);

impl Changes {
    fn of(running: &[RunningBuild], waiting: &[WaitingBuild]) -> Self {
        let running = running.iter().map(|run| &run.build);
        let builds = running.chain(waiting.iter().map(|entry| &entry.build));
        let mut changes = HashMap::new();
        for of in builds.filter_map(|build| build.of.as_ref()) {
            let next = Change(u32::try_from(changes.len()).unwrap_or(u32::MAX));
            changes.entry(of.clone()).or_insert(next);
        }
        Self(changes)
    }

    fn mark(&self, build: &Build, need: Need) -> Need {
        let change = build.of.as_ref().and_then(|of| self.0.get(of)).copied();
        Need { change, ..need }
    }
}

fn planned_run(run: &RunningBuild, conditions: &Conditions, changes: &Changes) -> plan::Running {
    let foreseen = run.build.foreseen(conditions.assumed);
    plan::Running {
        need: changes.mark(&run.build, foreseen.need),
        kind: match foreseen.unfamiliar {
            true => Kind::Unfamiliar,
            false => Kind::Build,
        },
        started: run.runs.map_or(conditions.now, |runs| runs.since),
    }
}

/// Plans again without the builds that another limit holds back, until it
/// holds back no more.
fn placed(
    (room, running): (Room, &[plan::Running]),
    (waiting, entries): (&[WaitingBuild], &[plan::Waiting]),
    refused: impl Fn(&[&QueueEntryId]) -> HashMap<QueueEntryId, HeldBy>,
) -> Vec<Outcome> {
    let mut holds: Vec<Option<HeldBy>> = vec![None; waiting.len()];
    loop {
        let (planned, kept): (Vec<&WaitingBuild>, Vec<plan::Waiting>) =
            (waiting.iter().zip(entries).zip(&holds))
                .filter(|(_, refused)| refused.is_none())
                .map(|((waiting, entry), _)| (waiting, entry.clone()))
                .unzip();
        let places: Vec<(&QueueEntryId, Outcome)> =
            (planned.iter().zip(plan(room, running, &kept)))
                .map(|(waiting, place)| {
                    let outcome = match place {
                        Place::Start if waiting.ready => Outcome::Starts,
                        place => Outcome::Waits(place),
                    };
                    (&waiting.build.id, outcome)
                })
                .collect();
        let starting: Vec<&QueueEntryId> = (places.iter())
            .filter(|(_, outcome)| *outcome == Outcome::Starts)
            .map(|(id, _)| *id)
            .collect();
        let mut more = refused(&starting);
        more.retain(|id, _| starting.contains(&id));
        if more.is_empty() {
            let mut places = places.into_iter().map(|(_, outcome)| outcome);
            return (holds.into_iter())
                .filter_map(|refused| refused.map(Outcome::Refused).or_else(|| places.next()))
                .collect();
        }
        for (entry, hold) in waiting.iter().zip(&mut holds) {
            if let Some(held) = more.remove(&entry.build.id) {
                *hold = Some(held);
            }
        }
    }
}

pub mod records;

#[cfg(test)]
mod tests;
