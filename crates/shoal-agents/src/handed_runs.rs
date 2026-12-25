mod carried;
mod service;

#[cfg(test)]
pub(crate) use carried::{carried, uncarried};

use std::{path::PathBuf, time::Duration};

use anyhow::{Context as _, Result, ensure};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use shoal_daemon_base::alerts::AlertKind;
use shoal_ids::{run_ids::RunId, space_ids::SpaceId};
use shoal_protocol::{
    handed_runs::{HandedRun, KeptRun, RunEnd, RunOutput, RunResult},
    processes::Identity,
    scope_tokens::ScopeToken,
    target_checks::idle_turn,
};
use shoal_states::states;
use shoal_store::kinds::{Index, Reference};
use shoal_store::{Key, State, Write};

use crate::kind_references::{self, OfSpace};
use crate::time::UnixTime;
use crate::{daemon::Records, follow_ups::FollowUps, messages};

pub use service::{Followers, Runner, RunnerExit, RunnerStart};

/// So its caller can still follow it.
const RETENTION: Duration = Duration::from_secs(60 * 60);

shoal_store::stored_record! {
    /// Kept until its space hands over another run [`RETENTION`] or more after it
    /// ended, or the space goes.
    pub(crate) RunKind(StoredRun) kind handed_runs {
        const REFERENCES: &'static [Reference<StoredRun>] = &[kind_references::space()];
        const INDEXES: &'static [Index<StoredRun>] = &[BY_SPACE];

        fn key(run: &StoredRun) -> Key {
            Key::new(run.run_id.as_str())
        }

        fn space(run: &StoredRun) -> Option<SpaceId> {
            Some(run.space_id.clone())
        }
    }
    schema = crate::SCHEMA;
    writer = RunWriter;
    samples = tests::samples();
}

const BY_SPACE: Index<StoredRun> = Index {
    name: "by_space",
    key: |run| Some(Key::new(run.space_id.as_str())),
};

#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRun {
    run_id: RunId,
    space_id: SpaceId,
    command: String,
    output: RunOutput,
    token: ScopeToken,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runner: Option<Identity>,
    started_at: UnixTime,
    /// Shoal's stop of the space's agent ended the clients the agent ran to
    /// follow the run.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    kept: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<Ended>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handed: Option<HandedRun>,
    /// Its runner starts as the space's agents resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    carried_in: Option<KeptRun>,
    /// A hand-over of its space to another machine carries it there, so its end
    /// here delivers no result.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    carried: bool,
}

impl OfSpace for StoredRun {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Ended {
    /// `None` where the runner exited without recording a result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<RunResult>,
    at: UnixTime,
    delivery: Delivery,
}

impl Ended {
    fn end(&self, run: &StoredRun) -> RunEnd {
        match self.result {
            Some(result) => RunEnd::Finished(result),
            None => RunEnd::Lost {
                seconds: self.at.duration_since(run.started_at).as_secs(),
            },
        }
    }
}

states!(
    Delivery {
        Follower => "follower",
        Update => "update",
        Carried => "carried",
    }
);

/// Shoal's stop of the agent ends the clients that agent ran, so the result of
/// a run the stop kept goes as an update whatever follows it.
fn delivery(run: &StoredRun, followed: bool) -> Delivery {
    match (run.carried, followed && !run.kept) {
        (true, _) => Delivery::Carried,
        (false, true) => Delivery::Follower,
        (false, false) => Delivery::Update,
    }
}

pub(crate) fn cancelled_by_leaving(run: &StoredRun) -> bool {
    run.ended.is_none() && !run.kept
}

fn restores_stopped_agent(run: &StoredRun) -> bool {
    run.ended.is_none() && delivery(run, true) == Delivery::Update
}

pub(crate) fn awaited_by_stopped_agent(state: &State, id: &SpaceId) -> bool {
    of_space(state, id).iter().any(restores_stopped_agent)
}

/// A client received the result after the agent's turn ended, and no turn
/// started since that could have read it.
fn missed(run: &StoredRun, idle_since: Option<UnixTime>) -> bool {
    match (run.ended, idle_since) {
        (Some(ended), Some(since)) => ended.delivery == Delivery::Follower && ended.at >= since,
        _ => false,
    }
}

fn expired(run: &StoredRun, now: UnixTime) -> bool {
    run.ended.is_some_and(|ended| ended.at + RETENTION <= now)
}

pub(crate) fn ended_with(
    run: &StoredRun,
    result: Option<RunResult>,
    (followed, now): (bool, UnixTime),
) -> Option<StoredRun> {
    let ended = Ended {
        result,
        at: now,
        delivery: delivery(run, followed),
    };
    (run.ended.is_none()).then(|| StoredRun {
        ended: Some(ended),
        ..run.clone()
    })
}

pub(crate) fn kept_for_stop(run: &StoredRun) -> Option<StoredRun> {
    (run.ended.is_none() && !run.kept).then(|| StoredRun {
        kept: true,
        ..run.clone()
    })
}

pub(crate) fn released(run: &StoredRun) -> Option<StoredRun> {
    (run.ended.is_none()).then(|| StoredRun {
        kept: false,
        ..run.clone()
    })
}

pub(crate) fn missed_sent(run: &StoredRun, idle_since: Option<UnixTime>) -> Option<StoredRun> {
    let ended = run.ended.filter(|_| missed(run, idle_since))?;
    let delivery = Delivery::Update;
    Some(StoredRun {
        ended: Some(Ended { delivery, ..ended }),
        ..run.clone()
    })
}

fn update(run: &StoredRun, ended: &Ended) -> String {
    let (end, seconds) = match ended.end(run) {
        RunEnd::Finished(result) => (
            format!("ended with exit code {}", result.code),
            result.seconds,
        ),
        RunEnd::Lost { seconds } => (
            "ended without a result: its runner exited before recording the exit code".to_owned(),
            seconds,
        ),
    };
    let took = shoal_daemon_base::log::elapsed(Duration::from_secs(seconds));
    format!(
        "Your `shoal run` command `{}` {end} after {took}. Its standard output is in {}, its standard error in {}.",
        run.command,
        run.output.stdout.display(),
        run.output.stderr.display()
    )
}

pub(crate) fn get(state: &State, id: &RunId) -> Option<StoredRun> {
    state.get::<RunKind>(&Key::new(id.as_str())).cloned()
}

fn of_space(state: &State, id: &SpaceId) -> Vec<StoredRun> {
    (state.find::<RunKind>(&BY_SPACE, &Key::new(id.as_str())))
        .cloned()
        .collect()
}

/// Returns the output files of the runs it removes.
fn insert(tx: &Write<'_>, run: StoredRun, now: UnixTime) -> Vec<PathBuf> {
    let expired: Vec<_> = (of_space(&tx.state(), &run.space_id).into_iter())
        .filter(|old| expired(old, now))
        .collect();
    for old in &expired {
        tx.remove(&RunWriter::new(), &Key::new(old.run_id.as_str()));
    }
    tx.put(&RunWriter::new(), run);
    (expired.into_iter())
        .flat_map(|old| [old.output.result(), old.output.stdout, old.output.stderr])
        .collect()
}

fn record_runner(tx: &Write<'_>, id: &RunId, runner: Identity) {
    if let Some(run) = get(&tx.state(), id) {
        let runner = Some(runner);
        tx.put(&RunWriter::new(), StoredRun { runner, ..run });
    }
}

fn discard(tx: &Write<'_>, records: &dyn Records, id: &RunId) -> Result<()> {
    if let Some(run) = get(&tx.state(), id) {
        records.scope().revoke(tx, &run.space_id, &run.token)?;
        tx.remove(&RunWriter::new(), &Key::new(id.as_str()));
    }
    Ok(())
}

/// A run that ended already stays as it ended.
fn end(
    tx: &Write<'_>,
    records: &dyn Records,
    id: &RunId,
    result: Option<RunResult>,
    (followed, now): (bool, UnixTime),
) -> Result<FollowUps> {
    let run = get(&tx.state(), id).with_context(|| format!("no run {id} is recorded"))?;
    let Some(ended) = ended_with(&run, result, (followed, now)) else {
        return Ok(FollowUps::default());
    };
    records.scope().revoke(tx, &run.space_id, &run.token)?;
    let as_update = (ended.ended).filter(|ended| ended.delivery == Delivery::Update);
    tx.put(&RunWriter::new(), ended);
    let Some(as_update) = as_update else {
        return Ok(FollowUps::default());
    };
    let (message, kind) = (update(&run, &as_update), AlertKind::CommandEnded);
    messages::queue_shoal_message(tx, records, &run.space_id, kind, &message)
}

fn keep_for_stop(tx: &Write<'_>, id: &SpaceId) -> Vec<RunId> {
    let kept: Vec<_> = (of_space(&tx.state(), id).iter())
        .filter_map(kept_for_stop)
        .collect();
    (kept.into_iter())
        .map(|run| {
            let id = run.run_id.clone();
            tx.put(&RunWriter::new(), run);
            id
        })
        .collect()
}

fn release(tx: &Write<'_>, runs: &[RunId]) {
    for id in runs {
        if let Some(run) = get(&tx.state(), id).as_ref().and_then(released) {
            tx.put(&RunWriter::new(), run);
        }
    }
}

fn send_missed(tx: &Write<'_>, records: &dyn Records, id: &SpaceId) -> Result<FollowUps> {
    let state = tx.state();
    let recorded = crate::turn_state::store::recorded(&state, id);
    let idle_since = recorded
        .filter(|recorded| idle_turn(Some(recorded.state)))
        .map(|recorded| recorded.since);
    let mut follow_ups = FollowUps::default();
    for run in of_space(&state, id) {
        let (Some(sent), Some(ended)) = (missed_sent(&run, idle_since), run.ended) else {
            continue;
        };
        let message = update(&run, &ended);
        tx.put(&RunWriter::new(), sent);
        let kind = AlertKind::CommandEnded;
        let queued = messages::queue_shoal_message(tx, records, id, kind, &message)?;
        follow_ups = follow_ups.and(queued);
    }
    Ok(follow_ups)
}

pub(crate) fn has_runs(state: &State, id: &SpaceId) -> bool {
    (state.find::<RunKind>(&BY_SPACE, &Key::new(id.as_str())))
        .any(|run| run.ended.is_none() && (run.handed.is_some() || run.carried_in.is_some()))
}

pub(crate) fn run_spaces(state: &State) -> impl Iterator<Item = &SpaceId> {
    state.all::<RunKind>().map(|run| &run.space_id)
}

/// A run a package brought here that waits for its runner has none to watch.
fn unended(state: &State) -> Vec<(RunId, Option<Identity>)> {
    (state.all::<RunKind>())
        .filter(|run| run.ended.is_none() && !carried::waits_to_start(run))
        .map(|run| (run.run_id.clone(), run.runner.clone()))
        .collect()
}

/// Ends with the exit code the command's wrapper exits with, so no package
/// carries it on.
fn end_kept(
    tx: &Write<'_>,
    records: &dyn Records,
    (space, id): (&SpaceId, &RunId),
    (followed, now): (bool, UnixTime),
) -> Result<FollowUps> {
    let run = get(&tx.state(), id).with_context(|| format!("no run {id} is recorded"))?;
    ensure!(
        run.space_id == *space,
        "run {id} belongs to space {}, not to the command's {space}",
        run.space_id
    );
    let result = RunResult {
        code: shoal_protocol::runs::ENDED_BY_STOP,
        seconds: now.duration_since(run.started_at).as_secs(),
    };
    end(tx, records, id, Some(result), (followed, now))
}

#[cfg(test)]
pub(crate) mod tests;
