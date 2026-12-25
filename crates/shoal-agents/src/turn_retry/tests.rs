use rusqlite::Connection;
use shoal_daemon_base::callers::Caller;
use std::time::Duration;

use anyhow::Context;
use shoal_core::paths::StateFiles;
use shoal_daemon_base::alerts::AlertKind;
use shoal_protocol::{agent::Agent, space_names::SpaceSelector};

use super::*;
use crate::{model::Workspace, stand_in::Fixture};
use tokio::sync::watch::Receiver;

#[test]
fn waits_double_from_half_a_minute_to_a_quarter_hour_spread_a_fifth() {
    let failure = TurnFailure::ServerError;
    let waits: Vec<_> = (1..=8)
        .map(|attempt| delay(failure, attempt, 0.5).as_secs())
        .collect();
    assert_eq!(waits, [30, 60, 120, 240, 480, 900, 900, 900]);
    assert_eq!(delay(failure, 1, 0.0).as_secs(), 24);
    assert_eq!(delay(failure, 1, 0.999_999).as_secs(), 36);
    assert_eq!(delay(failure, u32::MAX, 0.5).as_secs(), 900);
}

#[test]
fn usage_limits_back_off_to_hourly_attempts_without_a_cap() {
    let failure = TurnFailure::RateLimited;
    let waits: Vec<_> = (1..=10)
        .map(|attempt| delay(failure, attempt, 0.5).as_secs())
        .collect();
    assert_eq!(waits, [30, 60, 120, 240, 480, 960, 1920, 3600, 3600, 3600]);
    assert_eq!(delay(failure, u32::MAX, 0.5).as_secs(), 3600);
    assert_eq!(delay(failure, 10, 0.0).as_secs(), 2880);
    assert_eq!(delay(failure, 10, 0.999_999).as_secs(), 4320);
}

async fn agent(config: &str) -> (Fixture, Workspace, ExecutionId) {
    let fixture = Fixture::with_config(config).await;
    let (workspace, execution) = another_agent(&fixture, "agent").await;
    (fixture, workspace, execution)
}

async fn another_agent(fixture: &Fixture, name: &str) -> (Workspace, ExecutionId) {
    let workspace = fixture.workspace(name).await;
    let claude = Agent::from("claude");
    let execution = fixture.execution(&workspace, name, Some(claude)).await;
    (workspace, execution)
}

const RETRY_ON: &str = "[agents.profiles.claude]\nretry = true\n";

async fn retry(fixture: &Fixture, workspace: &Workspace) -> Option<TurnRetry> {
    get(&fixture.agents.store.state(), &workspace.id)
}

async fn fail(
    fixture: &Fixture,
    workspace: &Workspace,
    execution: &str,
    failure: impl Into<FailedTurn>,
) {
    let status = fixture
        .agents
        .report_turn_failure(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            failure.into(),
            Some(execution.into()),
            None,
            Default::default(),
            None,
        )
        .await
        .unwrap();
    assert_eq!(status.state, AgentState::Idle);
}

async fn report(fixture: &Fixture, workspace: &Workspace, execution: &str, state: AgentState) {
    fixture
        .agents
        .set_agent_state(
            &*fixture.daemon,
            &SpaceSelector::id(&workspace.id),
            state,
            Some(execution.into()),
            None,
        )
        .await
        .unwrap();
}

async fn deliver_now(fixture: &Fixture) -> Option<UnixTime> {
    fixture
        .agents
        .deliver_turn_retries(&*fixture.daemon, UnixTime::MAX)
        .await
        .unwrap()
}

fn now() -> UnixTime {
    UnixTime::now()
}

fn secs(seconds: u64) -> Duration {
    Duration::from_secs(seconds)
}

async fn messages(fixture: &Fixture, workspace: &Workspace) -> Vec<String> {
    fixture
        .agents
        .agent_messages(&*fixture.daemon, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap()
        .into_iter()
        .map(|message| message.message)
        .collect()
}

#[tokio::test]
async fn a_failed_turn_retries_by_default_and_asks_the_idle_agent_to_continue() {
    let (fixture, workspace, execution) = agent("").await;
    let before = now();
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    let after = now();
    let pending = retry(&fixture, &workspace).await.unwrap();
    assert_eq!(
        (pending.failure, pending.attempt, pending.delivered),
        (TurnFailure::Overloaded, 1, false)
    );
    assert!(
        (before + secs(24)..=after + secs(36)).contains(&pending.due_at),
        "{pending:?}"
    );
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    assert_eq!(retry(&fixture, &workspace).await.unwrap(), pending);
    let early = fixture
        .agents
        .deliver_turn_retries(&*fixture.daemon, pending.due_at - secs(1));
    assert_eq!(early.await.unwrap(), Some(pending.due_at));
    assert!(messages(&fixture, &workspace).await.is_empty());

    let due = fixture
        .agents
        .deliver_turn_retries(&*fixture.daemon, pending.due_at);
    assert_eq!(due.await.unwrap(), None);
    assert_eq!(
        messages(&fixture, &workspace).await,
        [continuation(TurnFailure::Overloaded, 1)]
    );
    assert!(retry(&fixture, &workspace).await.unwrap().delivered);

    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Working,
    )
    .await;
    assert!(retry(&fixture, &workspace).await.is_some());
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::ServerError,
    )
    .await;
    let second = retry(&fixture, &workspace).await.unwrap();
    assert_eq!((second.attempt, second.delivered), (2, false));
    deliver_now(&fixture).await;
    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Working,
    )
    .await;
    report(&fixture, &workspace, execution.as_str(), AgentState::Idle).await;
    assert_eq!(retry(&fixture, &workspace).await, None);
}

#[tokio::test]
async fn a_new_turn_or_a_busy_agent_cancels_a_retry() {
    let (fixture, workspace, execution) = agent(RETRY_ON).await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::ServerError,
    )
    .await;
    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Working,
    )
    .await;
    assert_eq!(retry(&fixture, &workspace).await, None);

    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::ServerError,
    )
    .await;
    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Waiting,
    )
    .await;
    assert_eq!(deliver_now(&fixture).await, None);
    assert_eq!(retry(&fixture, &workspace).await, None);
    assert!(messages(&fixture, &workspace).await.is_empty());
}

#[tokio::test]
async fn a_full_message_queue_defers_only_its_own_retry() {
    let (fixture, full, full_execution) = agent(RETRY_ON).await;
    let (open, open_execution) = another_agent(&fixture, "open").await;
    for n in 0..shoal_daemon_base::alerts::MAX_UNREAD {
        let kind = AlertKind::Message;
        (fixture.agents.queue_agent_message(
            &*fixture.daemon,
            &full.id,
            kind,
            format!("unread {n}"),
        ))
        .await
        .unwrap();
    }
    fail(
        &fixture,
        &full,
        full_execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    fail(
        &fixture,
        &open,
        open_execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    let at = now();
    let next = fixture
        .agents
        .deliver_turn_retries(&*fixture.daemon, at + secs(3600))
        .await
        .unwrap();
    assert_eq!(messages(&fixture, &open).await.len(), 1);
    assert!(retry(&fixture, &open).await.unwrap().delivered);
    let deferred = retry(&fixture, &full).await.unwrap();
    assert!(!deferred.delivered);
    assert_eq!(deferred.due_at, at + secs(3600 + 30));
    assert_eq!(next, Some(deferred.due_at));
}

async fn turn_failures(fixture: &Fixture) -> Vec<String> {
    (fixture.agents.store)
        .write(|tx| {
            let state = tx.state();
            let told: Vec<_> = (shoal_daemon_base::alerts::of_recipient(&state, None).into_iter())
                .filter(|kept| kept.kind() == AlertKind::TurnFailed)
                .map(|kept| (kept.id, kept.message().to_owned()))
                .collect();
            drop(state);
            shoal_daemon_base::alerts::delete_for(tx, None, told.iter().map(|(id, _)| *id));
            Ok(told.into_iter().map(|(_, message)| message).collect())
        })
        .await
        .unwrap()
}

#[tokio::test]
async fn a_failed_turn_with_retry_off_is_told_once_until_a_turn_goes_through() {
    let (fixture, workspace, execution) = agent("[agents.profiles.claude]\nretry = false\n").await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::RateLimited,
    )
    .await;
    assert_eq!(retry(&fixture, &workspace).await, None);
    assert!(messages(&fixture, &workspace).await.is_empty());
    let told = turn_failures(&fixture).await;
    assert_eq!(told.len(), 1, "{told:?}");

    for state in [AgentState::Working, AgentState::Waiting] {
        report(&fixture, &workspace, execution.as_str(), state).await;
        fail(
            &fixture,
            &workspace,
            execution.as_str(),
            TurnFailure::RateLimited,
        )
        .await;
    }
    report(&fixture, &workspace, execution.as_str(), AgentState::Idle).await;
    fail(&fixture, &workspace, execution.as_str(), TurnFailure::Other).await;
    assert_eq!(turn_failures(&fixture).await, Vec::<String>::new());
    let failure = super::unretried::failure(&fixture.agents.store.state(), &execution);
    assert_eq!(failure, Some(TurnFailure::Other));

    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Working,
    )
    .await;
    report(&fixture, &workspace, execution.as_str(), AgentState::Idle).await;
    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Working,
    )
    .await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    let told = turn_failures(&fixture).await;
    assert_eq!(told.len(), 1, "{told:?}");
}

#[tokio::test]
async fn a_failure_no_retry_fixes_is_told_with_retry_on() {
    let (fixture, workspace, execution) = agent("").await;
    fail(&fixture, &workspace, execution.as_str(), TurnFailure::Other).await;
    assert_eq!(retry(&fixture, &workspace).await, None);
    let told = turn_failures(&fixture).await;
    assert_eq!(told.len(), 1, "{told:?}");
}

#[tokio::test]
async fn an_outage_is_retried_until_it_ends_without_a_cap() {
    let (fixture, workspace, execution) = agent(RETRY_ON).await;
    for _ in 0..20 {
        fail(
            &fixture,
            &workspace,
            execution.as_str(),
            TurnFailure::Overloaded,
        )
        .await;
        deliver_now(&fixture).await;
        report(
            &fixture,
            &workspace,
            execution.as_str(),
            AgentState::Working,
        )
        .await;
    }
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    let pending = retry(&fixture, &workspace).await.unwrap();
    assert_eq!((pending.attempt, pending.delivered), (21, false));
    assert!(
        pending.due_at.duration_since(now()) <= secs(900 * 6 / 5),
        "{pending:?}"
    );
    assert!(fixture.recorded.notified.lock().unwrap().is_empty());
}

fn at_middle(now: UnixTime) -> Attempt {
    Attempt { now, spread: 0.5 }
}

#[tokio::test]
async fn a_reset_and_a_failure_hold_the_retry_in_either_order() -> Result<()> {
    let (fixture, workspace, execution) = agent("").await;
    report(&fixture, &workspace, execution.as_str(), AgentState::Idle).await;
    let (id, execution) = (workspace.id.clone(), execution.clone());
    let reset = UnixTime::from_seconds(4_000_000_000_000);
    let due_at = fixture
        .agents
        .store
        .write(move |tx| {
            let failure = TurnFailure::RateLimited;
            // Each runs whole: the reset is kept before the failure is
            // recorded, so the retry reads it ...
            let retrying = FollowUps::wake(Wake::TurnRetry);
            assert_eq!(
                record_reset(tx, &execution, Some(reset))?,
                FollowUps::default()
            );
            let failed_at = UnixTime::from_seconds(1000);
            let recorded = record_failure(
                tx,
                &Mutex::default(),
                &id,
                &execution,
                failure.into(),
                at_middle(failed_at),
            )?;
            assert_eq!(recorded, retrying);
            let first = get(&tx.state(), &id)
                .context("retry after the reset")?
                .due_at;
            cancel(tx, &id);
            assert_eq!(record_reset(tx, &execution, None)?, FollowUps::default());
            // ... or the failure is recorded first, and the reset holds it.
            let recorded = record_failure(
                tx,
                &Mutex::default(),
                &id,
                &execution,
                failure.into(),
                at_middle(failed_at),
            )?;
            assert_eq!(recorded, retrying);
            assert!(get(&tx.state(), &id).context("retry")?.due_at < reset);
            assert_eq!(record_reset(tx, &execution, Some(reset))?, retrying);
            let second = get(&tx.state(), &id).context("held retry")?.due_at;
            Ok::<_, anyhow::Error>((first, second))
        })
        .await?;
    assert_eq!(due_at, (reset + RESET_MARGIN, reset + RESET_MARGIN));
    Ok(())
}

#[tokio::test]
async fn a_postponed_delivery_keeps_a_reset_recorded_after_it_failed() -> Result<()> {
    let (fixture, workspace, execution) = agent("").await;
    report(&fixture, &workspace, execution.as_str(), AgentState::Idle).await;
    let (id, execution) = (workspace.id.clone(), execution.clone());
    let reset = UnixTime::from_seconds(4_000_000_000_000);
    let due_at = fixture
        .agents
        .store
        .write(move |tx| {
            let failure = TurnFailure::RateLimited.into();
            let failed_at = UnixTime::from_seconds(1000);
            let _retrying = record_failure(
                tx,
                &Mutex::default(),
                &id,
                &execution,
                failure,
                at_middle(failed_at),
            )?;
            // The reset lands between the failed delivery and its postponement.
            let _held = record_reset(tx, &execution, Some(reset))?;
            postpone(tx, &id, failed_at + FIRST_DELAY);
            Ok::<_, anyhow::Error>(get(&tx.state(), &id).context("held retry")?.due_at)
        })
        .await?;
    assert_eq!(due_at, reset + RESET_MARGIN);
    Ok(())
}

#[tokio::test]
async fn usage_limits_keep_retrying_beyond_a_week_and_survive_reopen() -> Result<()> {
    let (fixture, workspace, execution) = agent("").await;
    report(&fixture, &workspace, execution.as_str(), AgentState::Idle).await;
    let id = workspace.id.clone();
    let scheduling_execution = execution.clone();
    let records = fixture.agents.records.clone();
    let pending = fixture
        .agents
        .store
        .write(move |tx| {
            let failure = TurnFailure::RateLimited;
            let start = UnixTime::from_seconds(1000);
            let mut now = start;
            // Drive the scheduling clock, without sleeping through usage limits.
            while now < start + secs(8 * 24 * 60 * 60) {
                let _retrying = record_failure(
                    tx,
                    &Mutex::default(),
                    &id,
                    &scheduling_execution,
                    failure.into(),
                    at_middle(now),
                )?;
                let pending = get(&tx.state(), &id).context("pending usage-limit retry")?;
                assert!(pending.due_at > now);
                let delivered = deliver(tx, &*records, &id, pending.due_at)?;
                assert_eq!(delivered, FollowUps::wake(Wake::Messages));
                let state = tx.state();
                let held = shoal_daemon_base::alerts::of_recipient(&state, Some(&id));
                shoal_daemon_base::alerts::delete_for(
                    tx,
                    Some(&id),
                    held.into_iter().map(|kept| kept.id),
                );
                now = pending.due_at;
            }
            let _retrying = record_failure(
                tx,
                &Mutex::default(),
                &id,
                &scheduling_execution,
                failure.into(),
                at_middle(now),
            )?;
            get(&tx.state(), &id).context("retry after eight days")
        })
        .await?;
    assert!(pending.attempt > 8);
    let reopened = Connection::open(fixture.agents.paths.database())?;
    let reloaded = shoal_store::test_support::read_with(&reopened, crate::migrations::TESTED)?;
    assert_eq!(get(reloaded.state(), &workspace.id), Some(pending.clone()));
    drop(reloaded);
    drop(reopened);
    fixture
        .agents
        .deliver_turn_retries(&*fixture.daemon, pending.due_at)
        .await?;
    assert_eq!(
        messages(&fixture, &workspace).await,
        [continuation(TurnFailure::RateLimited, pending.attempt)]
    );
    assert!(fixture.recorded.notified.lock().unwrap().is_empty());

    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    let transient = retry(&fixture, &workspace)
        .await
        .context("transient retry")?;
    assert_eq!(transient.attempt, 1);
    deliver_now(&fixture).await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::RateLimited,
    )
    .await;
    let limited = retry(&fixture, &workspace)
        .await
        .context("usage-limit retry")?;
    assert_eq!(limited.attempt, 1);
    Ok(())
}

async fn connected(fixture: &Fixture, name: &str) -> (Workspace, ExecutionId, Receiver<bool>) {
    let workspace = fixture.workspace(name).await;
    let (execution, connection) = rerun(fixture, &workspace).await;
    (workspace, execution, connection)
}

async fn rerun(fixture: &Fixture, workspace: &Workspace) -> (ExecutionId, Receiver<bool>) {
    let daemon = &*fixture.daemon;
    let command = crate::executions::ExecutionKind::Command;
    let started = (fixture.agents)
        .begin_execution(daemon, workspace.id.as_str(), None, command, Caller::root())
        .await
        .unwrap();
    let agent = shoal_protocol::executions::TrackedAgent::named("claude");
    let (id, name) = (&started.plan.id, &workspace.name);
    (fixture.agents)
        .track_agent(
            daemon,
            id,
            &agent,
            &workspace.id,
            name,
            true,
            Duration::ZERO,
        )
        .await;
    (started.plan.id, started.stop)
}

async fn stored_reset(fixture: &Fixture, execution: &ExecutionId) -> Option<UnixTime> {
    upstream_reset(&fixture.agents.store.state(), execution)
}

async fn upstream(
    fixture: &Fixture,
    workspace: &Workspace,
    execution: &ExecutionId,
    reset: Option<UnixTime>,
) {
    let selector = SpaceSelector::id(&workspace.id);
    (fixture.agents)
        .report_upstream_reset(&*fixture.daemon, &selector, execution.clone(), reset)
        .await
        .unwrap();
}

async fn end_execution(fixture: &Fixture, id: &ExecutionId) {
    let id = id.clone();
    (fixture.agents.store)
        .write(move |db| {
            crate::executions::lifecycle::forget(db, &id, None)?;
            Ok(())
        })
        .await
        .unwrap();
}

/// Restores would wait for disk space otherwise.
const DISK_OFF: &str = "[machine.overload.disk]\nenabled = false\n";

#[tokio::test]
async fn a_rate_limit_retries_after_the_reset_its_error_states() {
    let fixture = Fixture::new().await;
    let (workspace, execution, _connection) = connected(&fixture, "agent").await;
    let reset = now() + secs(60 * 60);
    let stated = |failure| FailedTurn {
        failure,
        resets_at: Some(reset),
    };
    let limited = stated(TurnFailure::RateLimited);
    fail(&fixture, &workspace, execution.as_str(), limited).await;
    let pending = retry(&fixture, &workspace).await.unwrap();
    assert_eq!((pending.attempt, pending.due_at), (1, reset + RESET_MARGIN));

    // Only a rate limit's error is read for a reset.
    let (other, execution, _other_connection) = connected(&fixture, "other").await;
    let overloaded = stated(TurnFailure::Overloaded);
    fail(&fixture, &other, execution.as_str(), overloaded).await;
    let backoff = retry(&fixture, &other).await.unwrap();
    assert!(backoff.due_at < reset, "{backoff:?}");
}

#[tokio::test]
async fn a_reset_further_off_than_a_weekly_limit_holds_no_retry() {
    let fixture = Fixture::new().await;
    let (workspace, execution, _connection) = connected(&fixture, "agent").await;
    let failed = FailedTurn {
        failure: TurnFailure::RateLimited,
        resets_at: Some(UnixTime::from_seconds(now().seconds() * 1000)),
    };
    fail(&fixture, &workspace, execution.as_str(), failed).await;
    let backoff = retry(&fixture, &workspace).await.unwrap();
    assert!(backoff.due_at < now() + secs(60 * 60), "{backoff:?}");
}

#[tokio::test]
async fn a_retry_waits_past_the_reset_the_upstream_named() {
    let fixture = Fixture::new().await;
    let (workspace, execution, _connection) = connected(&fixture, "agent").await;
    // Resets far past any clock and long gone, so however slowly the test
    // runs, each wait is the reset's or the backoff's.
    let reset = UnixTime::from_seconds(4_000_000_000_000);
    upstream(&fixture, &workspace, &execution, Some(reset)).await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::RateLimited,
    )
    .await;
    let pending = retry(&fixture, &workspace).await.unwrap();
    assert_eq!(pending.due_at, reset + RESET_MARGIN);
    assert_eq!(deliver_now(&fixture).await, None);

    let (other, execution, _other_connection) = connected(&fixture, "other").await;
    fail(
        &fixture,
        &other,
        execution.as_str(),
        TurnFailure::RateLimited,
    )
    .await;
    let early = retry(&fixture, &other).await.unwrap();
    assert!(early.due_at < reset, "{early:?}");
    upstream(&fixture, &other, &execution, Some(reset)).await;
    let held = retry(&fixture, &other).await.unwrap();
    assert_eq!(
        (held.attempt, held.due_at),
        (early.attempt, reset + RESET_MARGIN)
    );
    upstream(&fixture, &other, &execution, Some(UnixTime::EPOCH)).await;
    assert_eq!(retry(&fixture, &other).await.unwrap().due_at, held.due_at);
    upstream(&fixture, &other, &execution, None).await;
    assert_eq!(stored_reset(&fixture, &execution).await, None);
    report(&fixture, &other, execution.as_str(), AgentState::Working).await;
    fail(
        &fixture,
        &other,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    let transient = retry(&fixture, &other).await.unwrap();
    assert!(transient.due_at < reset, "{transient:?}");
    upstream(&fixture, &other, &execution, Some(reset)).await;
    assert_eq!(stored_reset(&fixture, &execution).await, Some(reset));
    // A wrapper that only lost its connection may come back, and the reset
    // still holds for it; an execution that ended waits for nothing.
    fixture
        .agents
        .forget_proxy_reports(&*fixture.daemon, &execution, false)
        .await;
    assert_eq!(stored_reset(&fixture, &execution).await, Some(reset));
    fixture
        .agents
        .forget_proxy_reports(&*fixture.daemon, &execution, true)
        .await;
    assert_eq!(stored_reset(&fixture, &execution).await, None);
}

#[tokio::test]
async fn a_lost_connection_keeps_the_reset_and_an_ended_execution_drops_it() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let (workspace, execution, _connection) = connected(&fixture, "agent").await;
    let reset = UnixTime::from_seconds(4_000_000_000_000);
    upstream(&fixture, &workspace, &execution, Some(reset)).await;
    let kind = crate::executions::ExecutionKind::Command;
    (fixture
        .agents
        .finish_execution(daemon, execution.clone(), kind, None))
    .await
    .unwrap();
    assert_eq!(stored_reset(&fixture, &execution).await, Some(reset));
    (fixture
        .agents
        .finish_execution(daemon, execution.clone(), kind, Some(0)))
    .await
    .unwrap();
    assert_eq!(stored_reset(&fixture, &execution).await, None);
}

#[tokio::test]
async fn an_ended_execution_without_a_restore_drops_its_retry() {
    let fixture = Fixture::new().await;
    let (workspace, execution, _connection) = connected(&fixture, "agent").await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    end_execution(&fixture, &execution).await;
    assert_eq!(retry(&fixture, &workspace).await, None);
}

#[tokio::test]
async fn a_restore_that_leaves_the_queue_after_its_execution_drops_its_retry() {
    let fixture = Fixture::with_config(DISK_OFF).await;
    let daemon = &*fixture.daemon;
    let (workspace, execution, connection) = connected(&fixture, "agent").await;
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::RateLimited,
    )
    .await;
    (fixture.agents.stop_idle_agents(daemon, now() + secs(60)))
        .await
        .unwrap();
    assert!(*connection.borrow(), "the idle agent sleeps");
    (fixture.agents.queue_agent_restore(daemon, &execution))
        .await
        .unwrap();
    end_execution(&fixture, &execution).await;
    assert!(retry(&fixture, &workspace).await.is_some());

    fixture.agents.remove_restore(&execution).await;
    assert_eq!(retry(&fixture, &workspace).await, None);
    let waits = fixture.agents.waiting_turn_retry(&workspace.id).await;
    assert_eq!(waits.unwrap(), None);
}

#[test]
fn a_restore_that_leaves_the_queue_keeps_a_delivered_retry() {
    use shoal_store::test_support::{migrated_with, seeds, write};
    let mut db = migrated_with(crate::migrations::TESTED).unwrap();
    let tx = write(&mut db).unwrap();
    let id = seeds::ready_workspace(&tx, "repo", "work", "fix")
        .unwrap()
        .id;
    let execution = ExecutionId::from("ended");
    let pending = StoredRetry {
        failure: TurnFailure::Overloaded,
        attempt: 1,
        due_at: UnixTime::from_seconds(1_000),
        resets_at: None,
        limit: None,
    };
    store::put(&tx, &id, &execution, pending);
    store::mark_delivered(&tx, &id);
    store::restore_ended(&tx, &execution).unwrap();
    let kept = store::get(&tx.state(), &id);
    assert!(kept.is_some_and(|kept| kept.delivered));
}

#[test]
fn a_retry_held_past_a_reset_keeps_the_later_times() {
    let at = UnixTime::from_seconds;
    let reset = at(1_000);
    let early = StoredRetry {
        failure: TurnFailure::RateLimited,
        attempt: 1,
        due_at: at(900),
        resets_at: None,
        limit: None,
    };
    let held = early.held_past(reset);
    assert_eq!(
        (held.due_at, held.resets_at),
        (reset + RESET_MARGIN, Some(reset))
    );
    let later = StoredRetry {
        failure: TurnFailure::RateLimited,
        attempt: 1,
        due_at: at(5_000),
        resets_at: Some(at(2_000)),
        limit: None,
    };
    let held = later.held_past(reset);
    assert_eq!((held.due_at, held.resets_at), (at(5_000), Some(at(2_000))));
}

fn snapshot(delivered: bool, state: Option<(AgentState, &str)>, restored: bool) -> DueSnapshot {
    DueSnapshot {
        retry: store::Recorded {
            space: "work".into(),
            execution: "agent".into(),
            delivered,
            retry: StoredRetry {
                failure: TurnFailure::Overloaded,
                attempt: 2,
                due_at: UnixTime::from_seconds(100),
                resets_at: None,
                limit: None,
            },
        },
        state: state.map(|(state, execution)| (state, Some(execution.into()))),
        restored,
        work: Work::Unfinished,
    }
}

#[test]
fn a_retry_is_due_from_its_time_until_it_is_delivered() {
    let idle = Some((AgentState::Idle, "agent"));
    assert_eq!(
        due_of(&snapshot(false, idle, false), UnixTime::from_seconds(99)),
        None
    );
    assert_eq!(
        due_of(&snapshot(true, idle, false), UnixTime::from_seconds(100)),
        None
    );
    let due = due_of(&snapshot(false, idle, false), UnixTime::from_seconds(100));
    assert_eq!(
        due,
        Some(Due {
            failure: TurnFailure::Overloaded,
            attempt: 2,
            deliverable: true,
        })
    );
}

#[test]
fn a_due_retry_is_deliverable_to_its_idle_execution_or_queued_restore() {
    let at = UnixTime::from_seconds(100);
    let deliverable =
        |snapshot: DueSnapshot| due_of(&snapshot, at).is_some_and(|due| due.deliverable);
    assert!(deliverable(snapshot(
        false,
        Some((AgentState::Idle, "agent")),
        false
    )));
    assert!(!deliverable(snapshot(
        false,
        Some((AgentState::Working, "agent")),
        false
    )));
    assert!(!deliverable(snapshot(
        false,
        Some((AgentState::Idle, "other")),
        false
    )));
    assert!(deliverable(snapshot(false, None, true)));
    let done = DueSnapshot {
        work: Work::Done,
        ..snapshot(false, Some((AgentState::Idle, "agent")), true)
    };
    assert!(!deliverable(done));
}

#[test]
fn a_retry_of_an_agent_asleep_for_it_is_due_once_its_key_lifts() {
    let waited = limits::Waited {
        key: gateway_opus(),
        until: UnixTime::from_seconds(10_000),
    };
    let mut asleep = snapshot(false, None, true);
    asleep.retry.retry = asleep.retry.retry.clone().waiting_for(waited.clone());
    let before = UnixTime::from_seconds(500);
    assert_eq!(due_of(&asleep, before), None);
    let ends = waited.until + RESET_MARGIN;
    assert!(due_of(&asleep, ends).is_some_and(|due| due.deliverable));
    asleep.retry.retry = asleep.retry.retry.clone().lifted(before);
    assert!(due_of(&asleep, before).is_some_and(|due| due.deliverable));
}

#[test]
fn a_retry_waits_for_its_limit_instead_of_its_backoff() {
    let at = UnixTime::from_seconds;
    let execution = ExecutionId::from("agent");
    let waited = limits::Waited {
        key: gateway_opus(),
        until: at(10_000),
    };
    let retry = |waited, reset| {
        let attempt = at_middle(at(0));
        next_retry(
            None,
            &execution,
            TurnFailure::RateLimited,
            attempt,
            waited,
            reset,
        )
    };
    let keyed = retry(Some(waited.clone()), None);
    assert_eq!(
        (keyed.attempt, keyed.due_at, keyed.limit),
        (1, at(10_000) + RESET_MARGIN, Some(waited.key.clone()))
    );
    let stated = retry(Some(waited), Some(at(20_000)));
    assert_eq!(stated.due_at, at(20_000) + RESET_MARGIN);
    let backoff = retry(None, None);
    assert_eq!((backoff.due_at, backoff.limit), (at(30), None));
}

#[test]
fn a_repeated_failure_keeps_the_key_its_pending_retry_waits_for() {
    let at = UnixTime::from_seconds;
    let execution = ExecutionId::from("agent");
    let pending = StoredRetry {
        failure: TurnFailure::RateLimited,
        attempt: 1,
        due_at: at(10_000),
        resets_at: None,
        limit: Some(gateway_opus()),
    };
    let previous = PreviousAttempt {
        execution: execution.clone(),
        delivered: false,
        retry: pending.clone(),
    };
    let failure = TurnFailure::RateLimited;
    let again = next_retry(
        Some(previous),
        &execution,
        failure,
        at_middle(at(500)),
        None,
        None,
    );
    assert_eq!(again, pending);
}

fn gateway_opus() -> store::WaitedKey {
    store::WaitedKey {
        account: shoal_protocol::executions::UpstreamAccount {
            upstream: "https://gateway.example".into(),
            account: shoal_protocol::executions::AccountFingerprint::of_digest("5e8b".into()),
        },
        model: Some("opus".into()),
    }
}
