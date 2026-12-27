//! The `shoal run` commands their callers handed to runners Shoal started,
//! so that each outlives its caller's process tree: which clients follow
//! each, whether Shoal's stop of its space's agent keeps it, and how its
//! result reaches the space's agent. `docs/design/queue.md` says what ends
//! a run.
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

/// How long an ended run stays at least, so its caller can still follow
/// it.
const RETAIN: Duration = Duration::from_secs(60 * 60);

shoal_store::stored_record! {
    /// A run its caller handed to a runner, from its start until its space
    /// hands over another run [`RETAIN`] or more after it ended, or the
    /// space goes.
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

/// The runs of each space.
const BY_SPACE: Index<StoredRun> = Index {
    name: "by_space",
    key: |run| Some(Key::new(run.space_id.as_str())),
};

/// A handed run.
#[derive(Clone, Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredRun {
    run_id: RunId,
    space_id: SpaceId,
    /// The command, as `shoal queue` names it.
    command: String,
    output: RunOutput,
    /// The token the runner acts with until the run ends.
    token: ScopeToken,
    /// The runner's process, which a cancel stops, once it started.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runner: Option<Identity>,
    started_at: UnixTime,
    /// Shoal stopped the space's agent while the run lasted, which ended
    /// the clients the agent ran to follow it.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    kept: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ended: Option<Ended>,
    /// What its runner runs: what the caller handed, or for a run a
    /// package brought here, what its runner started with.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    handed: Option<HandedRun>,
    /// The run as a package of its space brought it from another machine,
    /// whose runner starts as the space's agents resume.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    carried_in: Option<KeptRun>,
    /// A hand-over of its space to another machine carries it there, so
    /// its end here delivers no result.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    carried: bool,
}

impl OfSpace for StoredRun {
    fn space_id(&self) -> &SpaceId {
        &self.space_id
    }
}

/// How a run ended, and where its result went.
#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub(crate) struct Ended {
    /// What its runner recorded, none where the runner exited without
    /// recording a result.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    result: Option<RunResult>,
    at: UnixTime,
    delivery: Delivery,
}

impl Ended {
    /// How `run`, which ended so, ended.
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
    /// Where the result of a run that ended went.
    Delivery {
        /// To the clients that followed it.
        Follower => "follower",
        /// To its space's agent, as an update.
        Update => "update",
        /// Nowhere: a hand-over carried the run on with its space.
        Carried => "carried",
    }
);

/// Where the result of `run`, which ends now, goes: nowhere for a run a
/// hand-over carries on, else to the clients that follow it, else as an
/// update. A run Shoal's stop of its agent kept goes as an update whatever
/// follows it, since that stop ends the clients the agent ran.
fn delivery(run: &StoredRun, followed: bool) -> Delivery {
    match (run.carried, followed && !run.kept) {
        (true, _) => Delivery::Carried,
        (false, true) => Delivery::Follower,
        (false, false) => Delivery::Update,
    }
}

/// Whether the last client following `run` cancels it as it leaves: it
/// still runs and no stop of Shoal's kept it.
pub(crate) fn cancelled_by_leaving(run: &StoredRun) -> bool {
    run.ended.is_none() && !run.kept
}

/// Whether the end of `run`, which has not ended, restores the agent that
/// Shoal stopped: its result reaches the agent as an update even while a
/// client follows it, as for a run the stop kept that no hand-over carries.
fn restores_stopped_agent(run: &StoredRun) -> bool {
    run.ended.is_none() && delivery(run, true) == Delivery::Update
}

/// Whether the space `id` has a run whose end restores its stopped agent,
/// as [`restores_stopped_agent`] says.
pub(crate) fn awaited_by_stopped_agent(state: &State, id: &SpaceId) -> bool {
    of_space(state, id).iter().any(restores_stopped_agent)
}

/// Whether a run of the space `id` has not ended.
pub(crate) fn unfinished(state: &State, id: &SpaceId) -> bool {
    of_space(state, id).iter().any(|run| run.ended.is_none())
}

/// Whether the agent of `run`'s space, idle since `idle_since`, missed its
/// result: a client following the run received it after the agent's turn
/// ended, and no turn started since that could have read it.
fn missed(run: &StoredRun, idle_since: Option<UnixTime>) -> bool {
    match (run.ended, idle_since) {
        (Some(ended), Some(since)) => ended.delivery == Delivery::Follower && ended.at >= since,
        _ => false,
    }
}

/// Whether `run` ended long enough before `now` to go.
fn expired(run: &StoredRun, now: UnixTime) -> bool {
    run.ended.is_some_and(|ended| ended.at + RETAIN <= now)
}

/// `run` ended with `result`, none for a lost run, at `now`, `followed` by
/// a client or not, its result going where [`delivery`] says, unless it
/// ended already.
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

/// `run` kept from the end of its clients for a stop of its agent, unless
/// it ended or a stop kept it already.
pub(crate) fn kept_for_stop(run: &StoredRun) -> Option<StoredRun> {
    (run.ended.is_none() && !run.kept).then(|| StoredRun {
        kept: true,
        ..run.clone()
    })
}

/// `run` that the end of its last client cancels again, unless it ended.
pub(crate) fn released(run: &StoredRun) -> Option<StoredRun> {
    (run.ended.is_none()).then(|| StoredRun {
        kept: false,
        ..run.clone()
    })
}

/// `run` with its result sent as an update, when the agent of its space,
/// idle since `idle_since`, [`missed`] it.
pub(crate) fn missed_sent(run: &StoredRun, idle_since: Option<UnixTime>) -> Option<StoredRun> {
    let ended = run.ended.filter(|_| missed(run, idle_since))?;
    let delivery = Delivery::Update;
    Some(StoredRun {
        ended: Some(Ended { delivery, ..ended }),
        ..run.clone()
    })
}

/// What the agent reads of `run`, which ended so.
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

/// The run `id`.
pub(crate) fn get(state: &State, id: &RunId) -> Option<StoredRun> {
    state.get::<RunKind>(&Key::new(id.as_str())).cloned()
}

fn of_space(state: &State, id: &SpaceId) -> Vec<StoredRun> {
    (state.find::<RunKind>(&BY_SPACE, &Key::new(id.as_str())))
        .cloned()
        .collect()
}

/// Record `run`, and remove the runs of its space that ended more than
/// [`RETAIN`] before `now`, returning their output files.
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

/// Record the process of the runner of `id`.
fn record_runner(tx: &Write<'_>, id: &RunId, runner: Identity) {
    if let Some(run) = get(&tx.state(), id) {
        let runner = Some(runner);
        tx.put(&RunWriter::new(), StoredRun { runner, ..run });
    }
}

/// Forget the run `id`, whose runner did not start, with its token.
fn discard(tx: &Write<'_>, records: &dyn Records, id: &RunId) -> Result<()> {
    if let Some(run) = get(&tx.state(), id) {
        records.scope().revoke(tx, &run.space_id, &run.token)?;
        tx.remove(&RunWriter::new(), &Key::new(id.as_str()));
    }
    Ok(())
}

/// Record that `id` ended with `result`, none for a lost run, at `now`,
/// `followed` by a client or not, revoke its runner's token, and send the
/// result as an update where [`delivery`] says. A run that ended already
/// stays as it ended.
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

/// Keep the running runs of the space `id` from the end of the clients its
/// agent ran, which Shoal stops now, and return the runs it newly kept.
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

/// Let the end of their clients cancel `runs` again, since the stop that
/// kept them was not delivered.
fn release(tx: &Write<'_>, runs: &[RunId]) {
    for id in runs {
        if let Some(run) = get(&tx.state(), id).as_ref().and_then(released) {
            tx.put(&RunWriter::new(), run);
        }
    }
}

/// Send the agent of the space `id`, which Shoal stopped, the results it
/// [`missed`] as updates.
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

/// Whether the space `id` has a run that waits or runs, which a package
/// carries.
pub(crate) fn has_runs(state: &State, id: &SpaceId) -> bool {
    (state.find::<RunKind>(&BY_SPACE, &Key::new(id.as_str())))
        .any(|run| run.ended.is_none() && (run.handed.is_some() || run.carried_in.is_some()))
}

/// The spaces of every recorded run.
pub(crate) fn run_spaces(state: &State) -> impl Iterator<Item = &SpaceId> {
    state.all::<RunKind>().map(|run| &run.space_id)
}

/// The runs that have not ended, with their runners' processes where
/// recorded. A run a package brought here that waits for its runner has
/// none to watch.
fn unended(state: &State) -> Vec<(RunId, Option<Identity>)> {
    (state.all::<RunKind>())
        .filter(|run| run.ended.is_none() && !carried::waits_to_start(run))
        .map(|run| (run.run_id.clone(), run.runner.clone()))
        .collect()
}

/// End `id`, a run of the space `space` whose command a stop ended and kept
/// for `shoal resume`, with the exit code the command's wrapper exits with,
/// so no package carries it on.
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
