//! Retrying a turn an API failure ended. `docs/design/agents.md` says when a
//! retry runs. The retry is persisted, so it outlasts a daemon restart and the
//! agent's sleep, and knows no agent: any report of a failed turn schedules
//! one, or tells of a turn Shoal does not retry.
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_store::{
    Write,
    spaces::{self, Work},
};
use std::{sync::Arc, time::Duration};

use anyhow::Result;
use shoal_daemon_base::slow_record;

use rusqlite::{Connection, OptionalExtension, params};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
pub use shoal_protocol::executions::{FailedTurn, TurnRetry};
use shoal_store::records::Json;

use self::unretried::Unretried;
use crate::{
    Agents,
    daemon::{Daemon, Records},
    log, messages,
    model::Space,
    state::{AgentState, QueueKind, TurnFailure},
    time::UnixTime,
};
use shoal_protocol::space_names::SpaceSelector;

pub mod held_wakes;
pub mod unretried;

shoal_store::stored_record! {
    /// When the upstream of an execution's proxy accepts requests again.
    pub ResetRecord(StoredReset) in execution_upstream_resets.record;
    schema = crate::SCHEMA;
    samples = vec![StoredReset { resets_at: UnixTime::from_seconds(1_795_721_037) }];
}

/// What the row of an upstream reset keeps.
#[derive(Serialize, Deserialize, JsonSchema)]
pub struct StoredReset {
    resets_at: UnixTime,
}

/// The wait before the first attempt, doubling for each later one.
const FIRST_DELAY_SECS: u64 = 30;
/// The longest wait before an attempt.
const MAX_DELAY_SECS: u64 = 15 * 60;
/// Usage limits may last a week, so keep checking at roughly hourly intervals.
const RATE_LIMIT_MAX_DELAY_SECS: u64 = 60 * 60;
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

pub fn get(db: &Connection, space_id: &SpaceId) -> Result<Option<TurnRetry>> {
    Ok(db
        .query_row(
            "SELECT failure,attempt,record,delivered FROM space_turn_retries
             WHERE space_id=?1",
            [space_id],
            |row| {
                Ok(TurnRetry {
                    failure: row.get(0)?,
                    attempt: row.get(1)?,
                    due_at: row.get::<_, Json<RetryRecord>>(2)?.into_inner().due_at,
                    delivered: row.get(3)?,
                })
            },
        )
        .optional()?)
}

/// Follow a reported turn state: a new turn cancels a retry not delivered
/// yet, and the end of the turn a delivered retry started finishes it.
pub(crate) fn follow_state(db: &Write<'_>, space_id: &SpaceId, state: AgentState) -> Result<()> {
    let delivered = match state {
        AgentState::Working => false,
        AgentState::Idle => true,
        AgentState::Waiting => return Ok(()),
    };
    db.execute(
        "DELETE FROM space_turn_retries WHERE space_id=?1 AND delivered=?2",
        params![space_id, delivered],
    )?;
    Ok(())
}

/// The wait before `attempt` for `failure`, spread by `spread` in `[0, 1)`.
fn delay(failure: TurnFailure, attempt: u32, spread: f64) -> Duration {
    let maximum = match failure {
        TurnFailure::RateLimited => RATE_LIMIT_MAX_DELAY_SECS,
        _ => MAX_DELAY_SECS,
    };
    let doublings = attempt.saturating_sub(1).min(16);
    let base = FIRST_DELAY_SECS.saturating_mul(1 << doublings).min(maximum);
    Duration::from_secs((base as f64 * (1.0 - JITTER + 2.0 * JITTER * spread)).round() as u64)
}

/// A random spread in `[0, 1)`.
fn spread() -> f64 {
    (uuid::Uuid::new_v4().as_u128() % 1_000_000) as f64 / 1_000_000.0
}

/// Record the turn `failed` ended in `execution` as its space's retry. It is
/// the next attempt after a delivered one, the first for a new execution or a
/// change between usage limits and transient failures, and the same one when
/// the failure is reported again before it is due. A delivered retry lasts only
/// until the turn it started ends, so a failure while it stands is that turn's,
/// though a restore runs it in a new execution. An attempt waits past the
/// [`known_reset`], read in the same transaction as a report of the proxy's, so
/// neither can slip between.
fn record_failure(
    tx: &Write<'_>,
    space_id: &SpaceId,
    execution: &ExecutionId,
    failed: FailedTurn,
    now: UnixTime,
    spread: f64,
) -> Result<()> {
    let reset = known_reset(tx, execution, failed, now)?;
    let previous = previous_attempt(tx, space_id)?;
    let (attempt, due_at) = next_attempt(previous, execution, failed.failure, now, spread);
    let due_at = reset.map_or(due_at, |reset| due_at.max(reset + RESET_MARGIN));
    let retry = Retry {
        failure: failed.failure,
        attempt,
        due_at,
        resets_at: reset,
    };
    save_retry(tx, space_id, execution, &retry)?;
    Ok(())
}

/// When the upstream refuses requests of `execution` until, as far as
/// Shoal knows after the turn `failed` ended at `now`: the later of what
/// its proxy last reported and, for a rate limit, what the turn's error
/// states, unless that is more than [`MAX_STATED_RESET`] away.
fn known_reset(
    db: &Connection,
    execution: &ExecutionId,
    failed: FailedTurn,
    now: UnixTime,
) -> Result<Option<UnixTime>> {
    let stated = (failed.resets_at).filter(|reset| {
        failed.failure == TurnFailure::RateLimited && *reset <= now + MAX_STATED_RESET
    });
    Ok(upstream_reset(db, execution)?.max(stated))
}

/// Keep `reset`, when the upstream of `execution`'s proxy refuses requests
/// until, and hold its pending turn retry until past it, together, so a
/// failure recorded at the same time sees one or the other; `None` forgets
/// it. Whether a pending retry was held.
fn record_reset(tx: &Write<'_>, execution: &ExecutionId, reset: Option<UnixTime>) -> Result<bool> {
    let Some(reset) = reset else {
        forget_upstream_reset(tx, execution)?;
        return Ok(false);
    };
    tx.execute(
        "INSERT INTO execution_upstream_resets(execution_id,record) VALUES (?1,?2)
         ON CONFLICT(execution_id) DO UPDATE SET record=excluded.record",
        params![
            execution,
            Json::<ResetRecord>::new(StoredReset { resets_at: reset })
        ],
    )?;
    let pending: Vec<(SpaceId, StoredRetry)> = tx
        .prepare(
            "SELECT space_id,record FROM space_turn_retries WHERE execution_id=?1 AND delivered=0",
        )?
        .query_map([execution], |row| {
            Ok((
                row.get(0)?,
                row.get::<_, Json<RetryRecord>>(1)?.into_inner(),
            ))
        })?
        .collect::<rusqlite::Result<_>>()?;
    for (space_id, retry) in &pending {
        put_record(tx, space_id, retry.held_past(reset))?;
    }
    Ok(!pending.is_empty())
}

/// When the upstream of `execution`'s proxy last said it refuses requests
/// until.
pub fn upstream_reset(db: &Connection, execution: &ExecutionId) -> Result<Option<UnixTime>> {
    let record = db
        .query_row(
            "SELECT record FROM execution_upstream_resets WHERE execution_id=?1",
            [execution],
            |row| row.get::<_, Json<ResetRecord>>(0),
        )
        .optional()?;
    Ok(record.map(|record| record.into_inner().resets_at))
}

/// Forget the reset `execution`'s proxy reported.
fn forget_upstream_reset(db: &Write<'_>, execution: &ExecutionId) -> Result<()> {
    db.execute(
        "DELETE FROM execution_upstream_resets WHERE execution_id=?1",
        [execution],
    )?;
    Ok(())
}

/// The persisted attempt whose execution and policy determine its successor.
struct PreviousAttempt {
    execution: ExecutionId,
    failure: TurnFailure,
    attempt: u32,
    due_at: UnixTime,
    delivered: bool,
}

/// Decode the space's most recent attempt, when one is recorded.
fn previous_attempt(db: &Connection, space_id: &SpaceId) -> Result<Option<PreviousAttempt>> {
    Ok(db
        .query_row(
            "SELECT execution_id,failure,attempt,record,delivered FROM space_turn_retries
             WHERE space_id=?1",
            [space_id],
            |row| {
                Ok(PreviousAttempt {
                    execution: row.get(0)?,
                    failure: row.get(1)?,
                    attempt: row.get(2)?,
                    due_at: row.get::<_, Json<RetryRecord>>(3)?.into_inner().due_at,
                    delivered: row.get(4)?,
                })
            },
        )
        .optional()?)
}

/// Keep a pending attempt of `execution` or advance a delivered one under
/// the same policy.
fn next_attempt(
    previous: Option<PreviousAttempt>,
    execution: &ExecutionId,
    failure: TurnFailure,
    now: UnixTime,
    spread: f64,
) -> (u32, UnixTime) {
    let limited = |failure| failure == TurnFailure::RateLimited;
    let previous = previous.filter(|previous| {
        (previous.delivered || previous.execution == *execution)
            && limited(previous.failure) == limited(failure)
    });
    match previous {
        Some(previous) if !previous.delivered => (previous.attempt, previous.due_at),
        Some(previous) => {
            let attempt = previous.attempt.saturating_add(1);
            (attempt, now + delay(failure, attempt, spread))
        }
        _ => (1, now + delay(failure, 1, spread)),
    }
}

shoal_store::stored_record! {
    /// When a space's turn retry is due, and the reset it waits past.
    pub RetryRecord(StoredRetry) in space_turn_retries.record;
    samples = vec![
        StoredRetry {
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: Some(UnixTime::from_seconds(1_795_720_977)),
        },
        StoredRetry {
            due_at: UnixTime::from_seconds(1_795_721_037),
            resets_at: None,
        },
    ];
}

/// What a space's retry row keeps beside its attempt.
#[derive(Clone, Copy, Serialize, Deserialize, JsonSchema)]
pub struct StoredRetry {
    due_at: UnixTime,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    resets_at: Option<UnixTime>,
}

impl StoredRetry {
    /// It held past the upstream's `reset`, keeping a later due time and
    /// reset.
    fn held_past(self, reset: UnixTime) -> Self {
        Self {
            due_at: self.due_at.max(reset + RESET_MARGIN),
            resets_at: Some(self.resets_at.map_or(reset, |known| known.max(reset))),
        }
    }
}

/// The next attempt of a space's retry, and the reset it waits past
/// when one is known.
struct Retry {
    failure: TurnFailure,
    attempt: u32,
    due_at: UnixTime,
    resets_at: Option<UnixTime>,
}

/// Persist the next attempt, replacing a previous one for the space.
fn save_retry(
    db: &Write<'_>,
    space_id: &SpaceId,
    execution: &ExecutionId,
    retry: &Retry,
) -> Result<()> {
    db.execute(
        "INSERT INTO space_turn_retries(space_id,execution_id,failure,attempt,delivered,record)
             VALUES (?1,?2,?3,?4,0,?5)
             ON CONFLICT(space_id) DO UPDATE SET execution_id=excluded.execution_id,
                 failure=excluded.failure,attempt=excluded.attempt,delivered=0,
                 record=excluded.record",
        params![
            space_id,
            execution,
            retry.failure,
            retry.attempt,
            Json::<RetryRecord>::new(StoredRetry {
                due_at: retry.due_at,
                resets_at: retry.resets_at,
            })
        ],
    )?;
    Ok(())
}

/// Drop the space's retry.
pub fn cancel(db: &Write<'_>, space_id: &SpaceId) -> Result<()> {
    db.execute(
        "DELETE FROM space_turn_retries WHERE space_id=?1",
        [space_id],
    )?;
    Ok(())
}

/// A due retry, with whether it may be delivered: the reporting execution
/// still runs the idle agent, or a restore of it waits in the queue, which
/// the message wakes, and the assignment is not finished.
struct Due {
    failure: TurnFailure,
    attempt: u32,
    deliverable: bool,
}

/// The spaces whose retry is due at `now`.
fn due_spaces(db: &Connection, now: UnixTime) -> Result<Vec<SpaceId>> {
    Ok((pending(db)?.into_iter())
        .filter(|(_, retry)| retry.due_at <= now)
        .map(|(space_id, _)| space_id)
        .collect())
}

/// The space's retry when it is still due at `now`.
fn due(db: &Write<'_>, space_id: &SpaceId, now: UnixTime) -> Result<Option<Due>> {
    let due = db
        .query_row(
            "SELECT r.failure,r.attempt,r.record,
                s.state IS 'idle' AND s.execution_id IS r.execution_id
                    OR EXISTS (SELECT 1 FROM agent_queue q
                        WHERE q.kind=?2 AND q.execution_id=r.execution_id)
             FROM space_turn_retries r
             LEFT JOIN space_agent_state s ON s.space_id=r.space_id
             WHERE r.space_id=?1 AND r.delivered=0",
            params![space_id, QueueKind::Restore],
            |row| {
                let due_at = row.get::<_, Json<RetryRecord>>(2)?.into_inner().due_at;
                let due = Due {
                    failure: row.get(0)?,
                    attempt: row.get(1)?,
                    deliverable: row.get(3)?,
                };
                Ok((due_at, due))
            },
        )
        .optional()?;
    let Some(mut due) = due.and_then(|(due_at, due)| (due_at <= now).then_some(due)) else {
        return Ok(None);
    };
    due.deliverable &= spaces::work(db, space_id)? == Work::Unfinished;
    Ok(Some(due))
}

/// When the next retry not yet delivered is due.
fn next_due(db: &Connection) -> Result<Option<UnixTime>> {
    Ok(pending(db)?
        .into_iter()
        .map(|(_, retry)| retry.due_at)
        .min())
}

/// Ask the agent to continue when the space's retry is still due at
/// `now` and may be delivered, queueing the message and marking the retry
/// delivered together, or drop a retry that may not be. One transaction
/// checks and delivers, so a turn that starts meanwhile never receives a
/// cancelled retry. Whether a message was queued.
fn deliver(
    tx: &Write<'_>,
    records: &dyn Records,
    space_id: &SpaceId,
    now: UnixTime,
) -> Result<bool> {
    let Some(due) = due(tx, space_id, now)? else {
        return Ok(false);
    };
    if due.deliverable {
        let message = continuation(due.failure, due.attempt);
        let kind = shoal_daemon_base::alerts::AlertKind::TurnRetried;
        messages::queue_shoal_message(tx, records, space_id, kind, &message)?;
        tx.execute(
            "UPDATE space_turn_retries SET delivered=1 WHERE space_id=?1",
            [space_id],
        )?;
    } else {
        cancel(tx, space_id)?;
    }
    Ok(due.deliverable)
}

/// Hold the space's retry until at least `due_at`, keeping a later
/// deadline, such as one a reset recorded after the failed delivery.
fn postpone(db: &Write<'_>, space_id: &SpaceId, due_at: UnixTime) -> Result<()> {
    if let Some((_, retry)) = pending_of(db, space_id)? {
        let due_at = retry.due_at.max(due_at);
        put_record(db, space_id, StoredRetry { due_at, ..retry })?;
    }
    Ok(())
}

/// The space's retry not delivered yet, with the failure it retries.
fn pending_of(db: &Connection, space_id: &SpaceId) -> Result<Option<(TurnFailure, StoredRetry)>> {
    Ok(db
        .prepare_cached(
            "SELECT failure,record FROM space_turn_retries WHERE space_id=?1 AND delivered=0",
        )?
        .query_row([space_id], |row| {
            Ok((
                row.get(0)?,
                row.get::<_, Json<RetryRecord>>(1)?.into_inner(),
            ))
        })
        .optional()?)
}

/// Each space's retry not delivered yet.
fn pending(db: &Connection) -> Result<Vec<(SpaceId, StoredRetry)>> {
    let mut statement =
        db.prepare_cached("SELECT space_id,record FROM space_turn_retries WHERE delivered=0")?;
    let rows = statement.query_map([], |row| {
        Ok((
            row.get(0)?,
            row.get::<_, Json<RetryRecord>>(1)?.into_inner(),
        ))
    })?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

/// Keep `retry` as the space's retry's due time and reset.
fn put_record(db: &Write<'_>, space_id: &SpaceId, retry: StoredRetry) -> Result<()> {
    db.execute(
        "UPDATE space_turn_retries SET record=?2 WHERE space_id=?1",
        params![space_id, Json::<RetryRecord>::new(retry)],
    )?;
    Ok(())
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
        self.store
            .write(move |tx| record_failure(tx, &id, &execution, failed, now, spread))
            .await?;
        self.signals.wake_turn_retry();
        Ok(())
    }

    /// Keep `reset`, which `execution`'s proxy reports as when the upstream
    /// refuses requests until, holding its pending turn retry until past
    /// it; `None` forgets it.
    pub async fn record_upstream_reset(
        &self,
        execution: ExecutionId,
        reset: Option<UnixTime>,
    ) -> Result<()> {
        if self
            .store
            .write(move |tx| record_reset(tx, &execution, reset))
            .await?
        {
            self.signals.wake_turn_retry();
        }
        Ok(())
    }

    /// The failure whose retry, not yet delivered, waits for the agent of
    /// the space `id`.
    pub async fn waiting_turn_retry(&self, id: &SpaceId) -> Result<Option<TurnFailure>> {
        let id = id.to_owned();
        let retry = self.store.read(move |tx| get(tx, &id)).await?;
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
    pub async fn deliver_turn_retries(&self, now: UnixTime) -> Result<Option<UnixTime>> {
        let due = self.store.read(move |tx| due_spaces(tx, now)).await?;
        for space_id in due {
            self.deliver_turn_retry(space_id, now).await?;
        }
        self.store.read(next_due).await
    }

    /// Deliver the space's retry due at `now`, or postpone it by the first
    /// delay when that fails.
    async fn deliver_turn_retry(&self, space_id: SpaceId, now: UnixTime) -> Result<()> {
        let (records, id) = (self.records.clone(), space_id.clone());
        match (self.store)
            .write(move |tx| deliver(tx, &*records, &id, now))
            .await
        {
            Ok(true) => self.signals.message_queued(),
            Ok(false) => {}
            Err(error) => {
                log!("turn retry for {space_id} not delivered: {error:#}");
                let due_at = now + Duration::from_secs(FIRST_DELAY_SECS);
                (self.store)
                    .write(move |tx| postpone(tx, &space_id, due_at))
                    .await?;
            }
        }
        Ok(())
    }
}

/// Deliver each retry when it is due, waking early when one is scheduled.
pub async fn run(agents: Arc<Agents>) {
    loop {
        let next = {
            let _operation = agents.gates.operation().await;
            let delivered = agents.deliver_turn_retries(UnixTime::now());
            slow_record::pass("turn retries", delivered).await
        };
        let wait = match next {
            Ok(Some(due)) => due
                .duration_since(UnixTime::now())
                .max(Duration::from_secs(1)),
            Ok(None) => IDLE_RECHECK,
            Err(error) => {
                log!("turn retries: {error:#}");
                Duration::from_secs(FIRST_DELAY_SECS)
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
