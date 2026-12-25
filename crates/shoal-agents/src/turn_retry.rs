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

const FIRST_DELAY: Duration = Duration::from_secs(30);
/// So agents that failed together do not all retry at once.
const JITTER: f64 = 0.2;
/// So the upstream has surely reset.
pub const RESET_MARGIN: Duration = Duration::from_secs(30);
/// Past a weekly usage limit's, so a reset further off, such as milliseconds
/// read as seconds, holds nothing back.
const MAX_STATED_RESET: Duration = Duration::from_secs(8 * 24 * 60 * 60);
const IDLE_RECHECK: Duration = Duration::from_secs(60 * 60);

pub fn get(state: &State, space_id: &SpaceId) -> Option<TurnRetry> {
    store::get(state, space_id).map(|recorded| TurnRetry {
        failure: recorded.retry.failure,
        attempt: recorded.retry.attempt,
        due_at: recorded.retry.due_at,
        delivered: recorded.delivered,
    })
}

/// The end of the turn a delivered retry started finishes it.
pub(crate) fn follow_state(db: &Write<'_>, space_id: &SpaceId, state: AgentState) {
    let delivered = match state {
        AgentState::Working => false,
        AgentState::Idle => true,
        AgentState::Waiting => return,
    };
    store::delete(db, space_id, Some(delivered));
}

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

fn delay(failure: TurnFailure, attempt: u32, spread: f64) -> Duration {
    let base = shoal_retry::delay_before(retry_delays(failure), attempt);
    let spread = 1.0 - JITTER + 2.0 * JITTER * spread;
    Duration::from_secs((base.as_secs_f64() * spread).round() as u64)
}

pub(crate) fn spread() -> f64 {
    (uuid::Uuid::new_v4().as_u128() % 1_000_000) as f64 / 1_000_000.0
}

/// The transaction reads all it decides from, so neither a report of the
/// proxy's limit nor one of its reset can slip between.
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

struct Attempt {
    now: UnixTime,
    spread: f64,
}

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

/// Keeps the reset and holds the pending retry together, so a failure recorded
/// at the same time sees one or the other.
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

pub fn upstream_reset(state: &State, execution: &ExecutionId) -> Option<UnixTime> {
    let reset = state.get::<ResetKind>(&Key::new(execution.as_str()))?;
    Some(reset.resets_at)
}

struct PreviousAttempt {
    execution: ExecutionId,
    delivered: bool,
    retry: StoredRetry,
}

fn previous_attempt(state: &State, space_id: &SpaceId) -> Option<PreviousAttempt> {
    store::get(state, space_id).map(|recorded| PreviousAttempt {
        execution: recorded.execution,
        delivered: recorded.delivered,
        retry: recorded.retry,
    })
}

/// A failure reported again before its retry is due keeps the attempt. A
/// delivered retry lasts only until the turn it started ends, so a failure
/// while it stands is that turn's, though a restore runs it in a new execution.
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

pub fn cancel(db: &Write<'_>, space_id: &SpaceId) {
    store::delete(db, space_id, None);
}

#[derive(Debug, PartialEq, Eq)]
struct Due {
    failure: TurnFailure,
    attempt: u32,
    deliverable: bool,
}

fn due_spaces(state: &State, now: UnixTime) -> Vec<SpaceId> {
    (store::pending(state, None).into_iter())
        .filter(|recorded| recorded.retry.due_at <= now)
        .map(|recorded| recorded.space)
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Unfinished,
    Done,
}

struct DueSnapshot {
    retry: store::Recorded,
    state: Option<(AgentState, Option<ExecutionId>)>,
    restored: bool,
    work: Work,
}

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

fn next_due(state: &State) -> Option<UnixTime> {
    (store::pending(state, None).into_iter())
        .map(|recorded| recorded.retry.due_at)
        .min()
}

/// One transaction checks and delivers, so a turn that starts meanwhile never
/// receives a cancelled retry.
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

/// Keeps a later deadline, such as one a reset recorded after the failed
/// delivery.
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

pub fn continuation(failure: TurnFailure, attempt: u32) -> String {
    format!(
        "Shoal: your last turn ended with an API error ({}). Continue the unfinished \
         work from where you left off. (Retry {attempt}.)",
        failure.describe()
    )
}

impl Agents {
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

    pub async fn waiting_turn_retry(&self, id: &SpaceId) -> Result<Option<TurnFailure>> {
        let retry = get(&self.store.state(), id);
        Ok(retry
            .filter(|retry| !retry.delivered)
            .map(|retry| retry.failure))
    }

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

    /// Each space's in a write of its own, so one that cannot be delivered,
    /// such as to a full message queue, holds up no other.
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
