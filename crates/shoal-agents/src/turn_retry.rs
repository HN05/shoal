//! Retrying a turn an API failure ended. `docs/design/agents.md` says when a
//! retry runs. The retry is persisted, so it outlasts a daemon restart and the
//! agent's sleep, and knows no agent: any report of a failed turn schedules
//! one, or tells of a turn Shoal does not retry.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::kinds::Reference;
use shoal_store::{Key, State, Write};
use std::{
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::Result;
use backon::ExponentialBuilder;
use shoal_daemon_base::signals::Wake;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub use shoal_protocol::executions::{FailedTurn, TurnRetry};

use self::unretried::Unretried;
use crate::kind_references::{self, OfExecution};
use crate::{
    Agents,
    daemon::{Daemon, Records},
    follow_ups::FollowUps,
    log, messages,
    model::Space,
    state::{AgentState, TurnFailure},
    time::UnixTime,
    upstream_limits::standing::Limits,
};
use shoal_protocol::space_names::SpaceSelector;

pub mod held_wakes;
pub mod limits;
pub mod store;
pub mod unretried;

use self::store::StoredRetry;

shoal_store::stored_record! {
    /// When the upstream of an execution's proxy accepts requests again.
    pub(crate) ResetKind(StoredReset) kind execution_upstream_resets {
        const REFERENCES: &'static [Reference<StoredReset>] = &[kind_references::execution()];

        fn key(reset: &StoredReset) -> Key {
            Key::new(reset.execution_id.as_str())
        }
    }
    schema = crate::SCHEMA;
    writer = ResetWriter;
    samples = vec![StoredReset {
        execution_id: "agent".into(),
        resets_at: UnixTime::from_seconds(1_795_721_037),
    }];
}

/// An upstream reset's record.
#[derive(Serialize, Deserialize, JsonSchema)]
pub(crate) struct StoredReset {
    execution_id: ExecutionId,
    resets_at: UnixTime,
}

impl OfExecution for StoredReset {
    fn execution_id(&self) -> &ExecutionId {
        &self.execution_id
    }
}

/// The wait before the first attempt.
const FIRST_DELAY: Duration = Duration::from_secs(30);
/// How far each wait is spread, as a fraction either way, so agents that
/// failed together do not all retry at once.
const JITTER: f64 = 0.2;
/// How long after a reset the upstream named the agent is asked, so the
/// upstream has surely reset.
pub const RESET_MARGIN: Duration = Duration::from_secs(30);
/// How far off a reset a turn's error states may be: past a weekly usage
/// limit's, so one that is further, such as milliseconds read as seconds,
/// holds nothing back.
const MAX_STATED_RESET: Duration = Duration::from_secs(8 * 24 * 60 * 60);
/// How often the loop looks again without a retry to wait for.
const IDLE_RECHECK: Duration = Duration::from_secs(60 * 60);

pub fn get(state: &State, space_id: &SpaceId) -> Option<TurnRetry> {
    store::get(state, space_id).map(|recorded| TurnRetry {
        failure: recorded.retry.failure,
        attempt: recorded.retry.attempt,
        due_at: recorded.retry.due_at,
        delivered: recorded.delivered,
    })
}

/// Follow a reported turn state: a new turn cancels a retry not delivered
/// yet, and the end of the turn a delivered retry started finishes it.
pub(crate) fn follow_state(db: &Write<'_>, space_id: &SpaceId, state: AgentState) {
    let delivered = match state {
        AgentState::Working => false,
        AgentState::Idle => true,
        AgentState::Waiting => return,
    };
    store::delete(db, space_id, Some(delivered));
}

/// The waits before the attempts for `failure`, which [`delay`] spreads.
/// Usage limits may last a week, so their attempts go on roughly hourly.
fn retry_delays(failure: TurnFailure) -> ExponentialBuilder {
    let longest = match failure {
        TurnFailure::RateLimited => Duration::from_secs(60 * 60),
        _ => Duration::from_secs(15 * 60),
    };
    ExponentialBuilder::new()
        .with_min_delay(FIRST_DELAY)
        .with_max_delay(longest)
}

/// The wait before `attempt` for `failure`, spread by `spread` in `[0, 1)`.
fn delay(failure: TurnFailure, attempt: u32, spread: f64) -> Duration {
    let base = shoal_retry::delay_before(retry_delays(failure), attempt);
    let spread = 1.0 - JITTER + 2.0 * JITTER * spread;
    Duration::from_secs((base.as_secs_f64() * spread).round() as u64)
}

/// A random spread in `[0, 1)`.
pub(crate) fn spread() -> f64 {
    (uuid::Uuid::new_v4().as_u128() % 1_000_000) as f64 / 1_000_000.0
}

/// Record the turn `failed` ended in `execution` as its space's retry, as
/// [`next_retry`] decides from the space's previous attempt, the limit of
/// `standing` it waits for and the [`known_reset`]. The transaction reads
/// them all, so neither a report of the proxy's limit nor one of its reset
/// can slip between.
fn record_failure(
    tx: &Write<'_>,
    standing: &Mutex<Limits>,
    space_id: &SpaceId,
    execution: &ExecutionId,
    failed: FailedTurn,
    attempt: Attempt,
) -> Result<FollowUps> {
    let waited = limits::waited(
        &standing.lock().unwrap(),
        execution,
        failed.failure,
        attempt.now,
    );
    let reset = known_reset(&tx.state(), execution, failed, attempt.now);
    let previous = previous_attempt(&tx.state(), space_id);
    let retry = next_retry(previous, execution, failed.failure, attempt, waited, reset);
    store::put(tx, space_id, execution, retry);
    Ok(FollowUps::wake(Wake::TurnRetry))
}

/// The retry of a turn of `execution` that ended on `failure`: its
/// [`next_attempt`], which waits for the `waited` limit to lift, else for
/// its backoff, and past `reset`.
fn next_retry(
    previous: Option<PreviousAttempt>,
    execution: &ExecutionId,
    failure: TurnFailure,
    attempt: Attempt,
    waited: Option<limits::Waited>,
    reset: Option<UnixTime>,
) -> StoredRetry {
    let retry = next_attempt(previous, execution, failure, attempt);
    let retry = match waited {
        Some(waited) => retry.waiting_for(waited),
        None => retry,
    };
    match reset {
        Some(reset) => retry.held_past(reset),
        None => retry,
    }
}

/// When a failed turn's retry is recorded, and the spread of its backoff.
struct Attempt {
    now: UnixTime,
    spread: f64,
}

/// When the upstream refuses requests of `execution` until, as far as
/// Shoal knows after the turn `failed` ended at `now`: the later of what
/// its proxy last reported and, for a rate limit, what the turn's error
/// states, unless that is more than [`MAX_STATED_RESET`] away.
fn known_reset(
    state: &State,
    execution: &ExecutionId,
    failed: FailedTurn,
    now: UnixTime,
) -> Option<UnixTime> {
    let stated = (failed.resets_at).filter(|reset| {
        failed.failure == TurnFailure::RateLimited && *reset <= now + MAX_STATED_RESET
    });
    upstream_reset(state, execution).max(stated)
}

/// Keep `reset`, when the upstream of `execution`'s proxy refuses requests
/// until, and hold its pending turn retry until past it, together, so a
/// failure recorded at the same time sees one or the other; `None` forgets
/// it. A held retry wakes their delivery to read its new time.
fn record_reset(
    tx: &Write<'_>,
    execution: &ExecutionId,
    reset: Option<UnixTime>,
) -> Result<FollowUps> {
    let Some(reset) = reset else {
        tx.remove(&ResetWriter::new(), &Key::new(execution.as_str()));
        return Ok(FollowUps::default());
    };
    let execution_id = execution.clone();
    let reset_record = StoredReset {
        execution_id,
        resets_at: reset,
    };
    tx.put(&ResetWriter::new(), reset_record);
    let pending = store::pending(&tx.state(), Some(execution));
    for recorded in &pending {
        store::set(tx, &recorded.space, recorded.retry.clone().held_past(reset));
    }
    Ok(FollowUps::wake_if(!pending.is_empty(), Wake::TurnRetry))
}

/// When the upstream of `execution`'s proxy last said it refuses requests
/// until.
pub fn upstream_reset(state: &State, execution: &ExecutionId) -> Option<UnixTime> {
    let reset = state.get::<ResetKind>(&Key::new(execution.as_str()))?;
    Some(reset.resets_at)
}

/// The persisted attempt whose execution and policy determine its successor.
struct PreviousAttempt {
    execution: ExecutionId,
    delivered: bool,
    retry: StoredRetry,
}

/// Decode the space's most recent attempt, when one is recorded.
fn previous_attempt(state: &State, space_id: &SpaceId) -> Option<PreviousAttempt> {
    store::get(state, space_id).map(|recorded| PreviousAttempt {
        execution: recorded.execution,
        delivered: recorded.delivered,
        retry: recorded.retry,
    })
}

/// The attempt of a turn of `execution` that ended on `failure`. It is the
/// next attempt after a delivered one, the first for a new execution or a
/// change between usage limits and transient failures, and the same one when
/// the failure is reported again before it is due, still waiting for the
/// limit it named. A delivered retry lasts only until the turn it started
/// ends, so a failure while it stands is that turn's, though a restore runs
/// it in a new execution.
fn next_attempt(
    previous: Option<PreviousAttempt>,
    execution: &ExecutionId,
    failure: TurnFailure,
    Attempt { now, spread }: Attempt,
) -> StoredRetry {
    let limited = |failure| failure == TurnFailure::RateLimited;
    let previous = previous.filter(|previous| {
        (previous.delivered || previous.execution == *execution)
            && limited(previous.retry.failure) == limited(failure)
    });
    let backoff = |attempt| StoredRetry {
        failure,
        attempt,
        due_at: now + delay(failure, attempt, spread),
        resets_at: None,
        limit: None,
    };
    match previous {
        Some(previous) if !previous.delivered => StoredRetry {
            failure,
            resets_at: None,
            ..previous.retry
        },
        Some(previous) => backoff(previous.retry.attempt.saturating_add(1)),
        None => backoff(1),
    }
}

/// Drop the space's retry.
pub fn cancel(db: &Write<'_>, space_id: &SpaceId) {
    store::delete(db, space_id, None);
}

/// A due retry, with whether it may be delivered: the reporting execution
/// still runs the idle agent, or a restore of it waits in the queue, which
/// the message wakes, and the assignment is not finished.
#[derive(Debug, PartialEq, Eq)]
struct Due {
    failure: TurnFailure,
    attempt: u32,
    deliverable: bool,
}

/// The spaces whose retry is due at `now`.
fn due_spaces(state: &State, now: UnixTime) -> Vec<SpaceId> {
    (store::pending(state, None).into_iter())
        .filter(|recorded| recorded.retry.due_at <= now)
        .map(|recorded| recorded.space)
        .collect()
}

/// Where a space's work stands, as `shoal done` records it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Unfinished,
    Done,
}

/// What decides whether a space's retry is due and may be delivered, as
/// one transaction reads it.
struct DueSnapshot {
    retry: store::Recorded,
    /// The space's last turn state and the execution that reported it.
    state: Option<(AgentState, Option<ExecutionId>)>,
    /// Whether a restore of the retry's execution waits in the queue.
    restored: bool,
    work: Work,
}

/// The space's retry when it is still due at `now`.
fn due(state: &State, records: &dyn Records, space_id: &SpaceId, now: UnixTime) -> Option<Due> {
    let retry = store::get(state, space_id)?;
    let turn = crate::turn_state::store::recorded(state, space_id);
    let snapshot = DueSnapshot {
        state: turn.map(|turn| (turn.state, turn.execution)),
        restored: crate::queue::store::restore_of(state, &retry.execution).is_some(),
        work: match records.spaces().space_done(state, space_id) {
            true => Work::Done,
            false => Work::Unfinished,
        },
        retry,
    };
    due_of(&snapshot, now)
}

/// The retry of `snapshot` when it is not delivered and due at `now`: it
/// may be delivered while the execution it retries still runs the idle
/// agent, or a restore of that execution waits in the queue, and the
/// space's work is unfinished.
fn due_of(snapshot: &DueSnapshot, now: UnixTime) -> Option<Due> {
    let retry = &snapshot.retry;
    if retry.delivered || retry.retry.due_at > now {
        return None;
    }
    let idle_in_it = snapshot.state.as_ref().is_some_and(|(state, execution)| {
        *state == AgentState::Idle && execution.as_ref() == Some(&retry.execution)
    });
    Some(Due {
        failure: retry.retry.failure,
        attempt: retry.retry.attempt,
        deliverable: (idle_in_it || snapshot.restored) && snapshot.work == Work::Unfinished,
    })
}

/// When the next retry not yet delivered is due.
fn next_due(state: &State) -> Option<UnixTime> {
    (store::pending(state, None).into_iter())
        .map(|recorded| recorded.retry.due_at)
        .min()
}

/// Ask the agent to continue when the space's retry is still due at
/// `now` and may be delivered, queueing the message and marking the retry
/// delivered together, or drop a retry that may not be. One transaction
/// checks and delivers, so a turn that starts meanwhile never receives a
/// cancelled retry.
fn deliver(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    now: UnixTime,
) -> Result<FollowUps> {
    let Some(due) = due(&tx.state(), records, space_id, now) else {
        return Ok(FollowUps::default());
    };
    if !due.deliverable {
        cancel(tx, space_id);
        return Ok(FollowUps::default());
    }
    let message = continuation(due.failure, due.attempt);
    let kind = shoal_daemon_base::alerts::AlertKind::TurnRetried;
    let follow_ups = messages::queue_shoal_message(tx, records, space_id, kind, &message)?;
    store::mark_delivered(tx, space_id);
    Ok(follow_ups)
}

/// Hold the space's retry until at least `due_at`, keeping a later
/// deadline, such as one a reset recorded after the failed delivery.
fn postpone(db: &Write<'_>, space_id: &SpaceId, due_at: UnixTime) {
    if let Some(recorded) = store::get(&db.state(), space_id).filter(|recorded| !recorded.delivered)
    {
        let due_at = recorded.retry.due_at.max(due_at);
        store::set(
            db,
            space_id,
            StoredRetry {
                due_at,
                ..recorded.retry
            },
        );
    }
}

/// The message that asks the agent to continue.
pub fn continuation(failure: TurnFailure, attempt: u32) -> String {
    format!(
        "Shoal: your last turn ended with an API error ({}). Continue the unfinished \
         work from where you left off. (Retry {attempt}.)",
        failure.describe()
    )
}

impl Agents {
    /// Schedule the retry of the turn `failed` ended in `execution` when
    /// its agent has `retry` on and a retry fixes the failure, or tell of
    /// the turn Shoal does not retry.
    /// Failures only log, since the report still records the agent idle.
    pub(crate) async fn retry_failed_turn(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        failed: FailedTurn,
        execution: &ExecutionId,
    ) {
        if let Err(error) = self
            .schedule_turn_retry(daemon, selector, failed, execution)
            .await
        {
            log!("turn retry for {selector}: {error:#}");
        }
    }

    async fn schedule_turn_retry(
        &self,
        daemon: &dyn Daemon,
        selector: &SpaceSelector,
        failed: FailedTurn,
        execution: &ExecutionId,
    ) -> Result<()> {
        let Some(agent) = self.agent_name(execution).await else {
            return Ok(());
        };
        let space = daemon.spaces().space(selector).await?;
        let failure = failed.failure;
        if let Some(reason) = Unretried::of(failure, self.retries(daemon, &space, &agent).await) {
            return self
                .leave_failed_turn(daemon, &space, execution, &agent, failure, reason)
                .await;
        }
        let (id, execution) = (space.id.clone(), execution.to_owned());
        let (now, spread) = (UnixTime::now(), spread());
        let standing = self.upstream_limits.clone();
        let attempt = Attempt { now, spread };
        let recorded = execution.clone();
        let follow_ups = (self.store)
            .write(move |tx| record_failure(tx, &standing, &id, &recorded, failed, attempt))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        self.switch_limited_agent(daemon, &space, (&execution, &agent), false)
            .await?;
        self.user_holds.release(&space.id);
        Ok(())
    }

    /// Keep `reset`, which `execution`'s proxy reports as when the upstream
    /// refuses requests until, holding its pending turn retry until past
    /// it; `None` forgets it.
    pub async fn record_upstream_reset(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        execution: ExecutionId,
        reset: Option<UnixTime>,
    ) -> Result<()> {
        let follow_ups = (self.store)
            .write(move |tx| record_reset(tx, &execution, reset))
            .await?;
        self.follow_up(daemon, follow_ups).await;
        Ok(())
    }

    /// The failure whose retry, not yet delivered, waits for the agent of
    /// the space `id`.
    pub async fn waiting_turn_retry(&self, id: &SpaceId) -> Result<Option<TurnFailure>> {
        let retry = get(&self.store.state(), id);
        Ok(retry
            .filter(|retry| !retry.delivered)
            .map(|retry| retry.failure))
    }

    /// Whether the AI tool `agent` names has `retry` on in `space`.
    async fn retries(
        &self,
        daemon: &dyn Daemon,
        space: &Space,
        agent: &crate::agent::Agent,
    ) -> bool {
        daemon
            .settings()
            .space_settings(space)
            .await
            .is_ok_and(|settings| {
                settings
                    .tools
                    .get(agent.name())
                    .is_some_and(|tool| tool.retry)
            })
    }

    /// Deliver the retries due at `now`, each space's in a write of its
    /// own, so one that cannot be delivered, such as to a full message
    /// queue, holds up no other and waits the first delay again. When the
    /// next one is due.
    pub async fn deliver_turn_retries(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        now: UnixTime,
    ) -> Result<Option<UnixTime>> {
        for space_id in due_spaces(&self.store.state(), now) {
            self.deliver_turn_retry(daemon, space_id, now).await?;
        }
        Ok(next_due(&self.store.state()))
    }

    /// Deliver the space's retry due at `now`, or postpone it by the first
    /// delay when that fails.
    async fn deliver_turn_retry(
        &self,
        daemon: &dyn crate::daemon::Daemon,
        space_id: SpaceId,
        now: UnixTime,
    ) -> Result<()> {
        let (records, id) = (self.records.clone(), space_id.clone());
        match (self.store)
            .write(move |tx| deliver(tx, &*records, &id, now))
            .await
        {
            Ok(follow_ups) => self.follow_up(daemon, follow_ups).await,
            Err(error) => {
                log!("turn retry for {space_id} not delivered: {error:#}");
                let due_at = now + FIRST_DELAY;
                (self.store)
                    .write(move |tx| {
                        postpone(tx, &space_id, due_at);
                        Ok(())
                    })
                    .await?;
            }
        }
        Ok(())
    }
}

/// Deliver each retry when it is due, waking early when one is scheduled.
pub async fn run(agents: Arc<Agents>, daemon: Arc<dyn crate::daemon::Daemon>) {
    loop {
        let next = {
            let _operation = agents.gates.operation().await;
            let delivered = agents.deliver_turn_retries(&*daemon, UnixTime::now());
            agents.slow_record.pass("turn retries", delivered).await
        };
        let wait = match next {
            Ok(Some(due)) => due
                .duration_since(UnixTime::now())
                .max(Duration::from_secs(1)),
            Ok(None) => IDLE_RECHECK,
            Err(error) => {
                log!("turn retries: {error:#}");
                FIRST_DELAY
            }
        };
        tokio::select! {
            () = agents.signals.turn_retry_woken() => {}
            () = tokio::time::sleep(wait) => {}
        }
    }
}

#[cfg(test)]
mod tests;
