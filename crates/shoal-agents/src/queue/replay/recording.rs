//! Read from a copy of a machine's store. Each wait its queue recorded is
//! joined to the run it started, or for an agent to the stop or exit that ended
//! it. Before the first wait the store keeps, each run stands in for the wait
//! it ran after.
use std::{collections::HashMap, time::Duration};

use anyhow::Result;
use serde::Serialize;
use shoal_daemon_base::run_usage::{RecordedRun, RunHistory, RunKey, RunStop, runs_since};
use shoal_ids::{queue_entry_ids::QueueEntryId, repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::{priority::Priority, rank::Tier, time::UnixTime};
use shoal_store::Read;

use super::{
    Arrival, Cpu, Follows, Load, Memory, Outside, Policy, Reaction, Recording, RunCurve, RunOf,
};
use crate::outside_memory::{self, Origin};
use crate::queue::waits::{QueueWait, Started, WaitKind, store::waits_since};

/// The run starts once the wrapper hears of its admission, and its duration
/// leaves its pauses out.
const RUN_START_TOLERANCE: Duration = Duration::from_secs(30 * 60);

#[derive(Debug, Clone, Default)]
pub struct Recorded {
    pub waits: Vec<Started>,
    pub unwaited: Unwaited,
    pub runs: Vec<RecordedRun>,
    pub agent_ends: Vec<(SpaceId, UnixTime)>,
    pub origins: Vec<Origin>,
    /// Those before the window included: the moves of the repository's default
    /// branch.
    pub seed_requests: Vec<(RepositoryId, UnixTime)>,
}

#[derive(Debug, Clone, Default)]
pub struct Unwaited {
    /// Each stands in as a wait of no rank that waited for nothing.
    pub runs: Vec<Started>,
    pub agent_starts: usize,
    pub until: Option<UnixTime>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct WithoutWaits {
    pub runs: usize,
    pub agent_starts: usize,
    pub until: Option<UnixTime>,
}

impl WithoutWaits {
    pub fn render(&self) -> String {
        if self.runs == 0 && self.agent_starts == 0 {
            return String::new();
        }
        let mut text = match self.until {
            Some(until) => format!("Without recorded waits, before {}\n", until.local_minutes()),
            None => "Without recorded waits\n".to_owned(),
        };
        if self.runs > 0 {
            text += &format!(
                "  {} runs arrive as they started, at the default priority and the new tier,\n  \
                 since the store keeps neither their ranks nor how long they waited\n",
                self.runs
            );
        }
        if self.agent_starts > 0 {
            text += &format!(
                "  {} agent starts are left out, since no record keeps their memory\n",
                self.agent_starts
            );
        }
        text
    }
}

impl Recorded {
    pub fn starts(&self) -> impl Iterator<Item = &Started> {
        self.unwaited.runs.iter().chain(&self.waits)
    }

    pub fn without_waits(&self) -> WithoutWaits {
        WithoutWaits {
            runs: self.unwaited.runs.len(),
            agent_starts: self.unwaited.agent_starts,
            until: self.unwaited.until,
        }
    }
}

pub fn read(db: &Read<'_>, window: Duration) -> Result<Recorded> {
    let since = latest_start(db)?.map_or(UnixTime::EPOCH, |latest| latest - window);
    read_since(db, since)
}

pub fn latest_start(db: &Read<'_>) -> Result<Option<UnixTime>> {
    let waits = waits_since(db.state(), UnixTime::EPOCH);
    let runs = runs_since(db.state(), UnixTime::EPOCH)?;
    let wait = waits.last().map(|last| last.at);
    Ok(wait.max(runs.iter().map(run_start).max()))
}

pub fn read_since(db: &Read<'_>, since: UnixTime) -> Result<Recorded> {
    let waits = waits_since(db.state(), UnixTime::EPOCH);
    let runs = runs_since(db.state(), UnixTime::EPOCH)?;
    let agent_starts = shoal_daemon_base::events::agent_starts(db, since)?;
    let starts = starts_since(waits, &runs, &agent_starts, since);
    Ok(Recorded {
        waits: starts.waits,
        unwaited: starts.unwaited,
        runs,
        agent_ends: shoal_daemon_base::events::agent_ends(db, since)?,
        origins: outside_memory::origins(db.state()),
        seed_requests: starts.seed_requests,
    })
}

struct Starts {
    waits: Vec<Started>,
    unwaited: Unwaited,
    seed_requests: Vec<(RepositoryId, UnixTime)>,
}

fn starts_since(
    mut waits: Vec<Started>,
    runs: &[RecordedRun],
    agent_starts: &[(SpaceId, UnixTime)],
    since: UnixTime,
) -> Starts {
    let until = waits.first().map(|first| first.at);
    let mut stand_ins = stand_ins(runs, until);
    let seed_requests = (stand_ins.iter().chain(&waits))
        .filter(|started| started.wait.kind == WaitKind::SeedBuild)
        .filter_map(|started| Some((started.wait.repository.clone()?, started.wait.queued_at)))
        .collect();
    waits.retain(|started| started.at >= since);
    stand_ins.retain(|started| started.at >= since);
    let agent_starts = (agent_starts.iter())
        .filter(|(_, at)| until.is_none_or(|until| *at < until))
        .count();
    Starts {
        waits,
        unwaited: Unwaited {
            runs: stand_ins,
            agent_starts,
            until,
        },
        seed_requests,
    }
}

fn stand_ins(runs: &[RecordedRun], until: Option<UnixTime>) -> Vec<Started> {
    let mut stand_ins: Vec<Started> = (runs.iter())
        .filter(|run| until.is_none_or(|until| run_start(run) < until))
        .map(|run| {
            let at = run_start(run);
            Started {
                at,
                wait: QueueWait {
                    entry: QueueEntryId::from("run".to_owned()),
                    kind: run_kind(&run.key),
                    repository: Some(run.repository.clone()),
                    space: None,
                    run: Some(run.key.clone()),
                    rank: None,
                    light: false,
                    memory: run.usage.estimate,
                    queued_at: at,
                    holds: Vec::new(),
                    pooled: false,
                },
            }
        })
        .collect();
    stand_ins.sort_by_key(|started| started.at);
    stand_ins
}

fn run_kind(key: &RunKey) -> WaitKind {
    match key {
        RunKey::CiJob { .. } => WaitKind::Job,
        RunKey::Command(_) => WaitKind::Command,
        RunKey::SeedBuild { .. } => WaitKind::SeedBuild,
    }
}

pub(in crate::queue::replay) fn run_start(run: &RecordedRun) -> UnixTime {
    run.usage.ended_at - run.usage.duration
}

pub fn recording(recorded: Recorded, memory: Memory, cpu: Cpu) -> (Recording, LeftOut) {
    recording_from(recorded, (memory, cpu), None)
}

pub fn recording_at(
    recorded: Recorded,
    memory: Memory,
    cpu: Cpu,
    start: UnixTime,
) -> (Recording, LeftOut) {
    recording_from(recorded, (memory, cpu), Some(start))
}

/// Without `start`, the runs split at the first wait and the memory outside at
/// the first arrival the recording keeps.
fn recording_from(
    recorded: Recorded,
    (memory, cpu): (Memory, Cpu),
    start: Option<UnixTime>,
) -> (Recording, LeftOut) {
    let Recorded {
        waits,
        unwaited,
        runs,
        agent_ends,
        origins,
        seed_requests: _,
    } = recorded;
    let waits: Vec<Started> = unwaited.runs.into_iter().chain(waits).collect();
    let first = start.or_else(|| waits.iter().map(|started| started.wait.queued_at).min());
    let (before, mut runs): (Vec<_>, Vec<_>) =
        (runs.into_iter()).partition(|run| first.is_some_and(|first| run.usage.ended_at < first));
    let mut ends: HashMap<SpaceId, Vec<UnixTime>> = HashMap::new();
    for (space, at) in agent_ends {
        ends.entry(space).or_default().push(at);
    }
    let mut arrivals = Vec::new();
    let mut left_out = LeftOut::default();
    for (number, started) in waits.into_iter().enumerate() {
        let wait = &started.wait;
        let (peak, runs_for, curve, arguments) = match wait.kind {
            WaitKind::Launch | WaitKind::Restore | WaitKind::Review => (
                wait.memory.unwrap_or(0),
                agent_runs_for(&ends, wait.space.as_ref(), started.at),
                None,
                None,
            ),
            WaitKind::Job | WaitKind::Command | WaitKind::SeedBuild => {
                match take_run(&mut runs, &started) {
                    Some(run) if stopped_by_shoal(&run) => {
                        left_out.stopped += 1;
                        continue;
                    }
                    Some(run) => (
                        run.usage.peak_memory,
                        Some(run.usage.duration),
                        RunCurve::of(&run.usage.curve),
                        run.usage.arguments,
                    ),
                    None => {
                        left_out.lost += 1;
                        continue;
                    }
                }
            }
        };
        let (priority, tier) = wait.rank.map_or((Priority::default(), Tier::New), |rank| {
            (rank.priority, rank.base)
        });
        let run = (wait.repository.clone())
            .zip(wait.run.clone())
            .map(|(repository, key)| RunOf {
                repository,
                key,
                arguments,
            });
        arrivals.push(Arrival {
            id: format!("{} {number}", wait.entry).into(),
            kind: wait.kind,
            repository: wait.repository.clone(),
            space: wait.space.clone(),
            priority,
            tier,
            at: wait.queued_at,
            light: wait.light,
            run,
            estimate: wait.memory,
            peak,
            curve,
            runs_for,
            started_at: started.at,
            pooled: wait.pooled,
            follows: None,
            needs: Vec::new(),
            exclusive: Vec::new(),
        });
    }
    let arrived = start.or_else(|| arrivals.iter().map(|arrival| arrival.at).min());
    let recording = Recording {
        memory,
        cpu,
        load: Load::default(),
        outside: outside(origins, arrived),
        arrivals,
        history: histories(before),
        policy: Policy::default(),
        reaction: Reaction::default(),
    };
    (recording, left_out)
}

/// Work that a policy delays or hastens then brings the space's next command on
/// later or sooner.
pub fn follow_spaces(arrivals: &mut [Arrival]) {
    struct Event {
        at: UnixTime,
        work: QueueEntryId,
        arrived: (UnixTime, usize),
    }
    let mut events: HashMap<SpaceId, Vec<Event>> = HashMap::new();
    for (place, arrival) in arrivals.iter().enumerate() {
        let Some(space) = &arrival.space else {
            continue;
        };
        let at = match arrival.kind {
            WaitKind::Launch | WaitKind::Restore => Some(arrival.started_at),
            WaitKind::Command => (arrival.runs_for).map(|ran| arrival.started_at + ran),
            WaitKind::Review | WaitKind::Job | WaitKind::SeedBuild => None,
        };
        if let Some(at) = at {
            let of_space = events.entry(space.clone()).or_default();
            of_space.push(Event {
                at,
                work: arrival.id.clone(),
                arrived: (arrival.at, place),
            });
        }
    }
    for (place, arrival) in arrivals.iter_mut().enumerate() {
        if arrival.kind != WaitKind::Command {
            continue;
        }
        let before = (arrival.space.as_ref())
            .and_then(|space| events.get(space))
            .into_iter()
            .flatten()
            .filter(|event| event.at <= arrival.at && event.arrived < (arrival.at, place))
            .max_by_key(|event| (event.at, event.arrived));
        arrival.follows = before.map(|event| Follows {
            work: event.work.clone(),
            gap: arrival.at.duration_since(event.at),
        });
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
pub struct LeftOut {
    pub lost: usize,
    pub stopped: usize,
}

fn stopped_by_shoal(run: &RecordedRun) -> bool {
    matches!(
        run.usage.stop,
        Some(RunStop::Protection | RunStop::Displaced | RunStop::LongPause)
    )
}

fn histories(runs: Vec<RecordedRun>) -> HashMap<RepositoryId, RunHistory> {
    let mut histories: HashMap<RepositoryId, RunHistory> = HashMap::new();
    for run in runs {
        (histories.entry(run.repository))
            .or_default()
            .record(&run.key, &run.usage);
    }
    histories
}

/// The origins that ended by `first` start its margin, as the daemon knew them,
/// and the others say how far it grew past the first of their readings, which
/// the memory the replay is given counts.
fn outside(mut origins: Vec<Origin>, first: Option<UnixTime>) -> Outside {
    origins.sort_by_key(|origin| origin.at);
    let (before, during): (Vec<_>, Vec<_>) = (origins.into_iter())
        .partition(|origin| first.is_none_or(|first| origin.ended_at() <= first));
    let baseline = during.first().map_or(0, |origin| origin.outside);
    let growth = (during.iter())
        .map(|origin| (origin.at, origin.outside.saturating_sub(baseline)))
        .collect();
    Outside { before, growth }
}

fn agent_runs_for(
    ends: &HashMap<SpaceId, Vec<UnixTime>>,
    space: Option<&SpaceId>,
    started: UnixTime,
) -> Option<Duration> {
    let end = (ends.get(space?)?.iter()).find(|end| **end >= started)?;
    Some(end.duration_since(started))
}

/// Of the runs of its key, the one whose start lies nearest, within
/// [`RUN_START_TOLERANCE`].
fn take_run(runs: &mut Vec<RecordedRun>, started: &Started) -> Option<RecordedRun> {
    let wait = &started.wait;
    let (repository, key) = (wait.repository.as_ref()?, wait.run.as_ref()?);
    let gap = |run: &RecordedRun| run_start(run).abs_diff(started.at);
    let (index, _) = (runs.iter().enumerate())
        .filter(|(_, run)| run.repository == *repository && run.key == *key)
        .map(|(index, run)| (index, gap(run)))
        .filter(|(_, gap)| *gap <= RUN_START_TOLERANCE)
        .min_by_key(|(_, gap)| *gap)?;
    Some(runs.swap_remove(index))
}

#[cfg(test)]
mod tests;
