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

/// A workspace whose `claude` agent runs in the returned execution, with
/// `config` as the global config.
async fn agent(config: &str) -> (Fixture, Workspace, ExecutionId) {
    let fixture = Fixture::with_config(config).await;
    let (workspace, execution) = another_agent(&fixture, "agent").await;
    (fixture, workspace, execution)
}

/// Another workspace `name` whose `claude` agent runs in the returned
/// execution.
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

/// Make the pending retry due now and deliver it.
/// Deliver every pending retry, however far off it is due.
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
    // A second report of the same failure, such as from a proxy, keeps it.
    fail(
        &fixture,
        &workspace,
        execution.as_str(),
        TurnFailure::Overloaded,
    )
    .await;
    assert_eq!(retry(&fixture, &workspace).await.unwrap(), pending);
    // Nothing is delivered before it is due.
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

    // The turn it starts failing again counts the next attempt.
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
    // The turn ending normally finishes it.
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
    // The user's prompt starts a turn before the retry is due.
    report(
        &fixture,
        &workspace,
        execution.as_str(),
        AgentState::Working,
    )
    .await;
    assert_eq!(retry(&fixture, &workspace).await, None);

    // An agent that is no longer idle when the retry is due is not asked.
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
    // The full queue's retry waits the first delay again rather than
    // retrying at once.
    let deferred = retry(&fixture, &full).await.unwrap();
    assert!(!deferred.delivered);
    assert_eq!(deferred.due_at, at + secs(3600 + 30));
    assert_eq!(next, Some(deferred.due_at));
}

/// The messages of the turn failures Shoal told of since the last look,
/// which this look deletes.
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

    // Later turns failing, read notification or not, add nothing, and the
    // agent waiting for the user is no turn that went through.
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
    // The space's status names the latest failure of the run.
    let failure = super::unretried::failure(&fixture.agents.store.state(), &execution);
    assert_eq!(failure, Some(TurnFailure::Other));

    // Once a turn ends normally, the next failed one is told again.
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

/// An attempt at `now`, spread to the middle of its backoff.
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

    // A transient failure after a long usage limit starts its own backoff.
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

/// A workspace `name` whose `claude` agent runs connected in the returned
/// execution, and the receiver that keeps its connection open.
async fn connected(fixture: &Fixture, name: &str) -> (Workspace, ExecutionId, Receiver<bool>) {
    let workspace = fixture.workspace(name).await;
    let (execution, connection) = rerun(fixture, &workspace).await;
    (workspace, execution, connection)
}

/// A new execution of the connected `claude` agent in `workspace`, as a
/// restore runs it, and the receiver keeping its connection open.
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

/// The reset `execution`'s proxy reported, as the daemon keeps it.
async fn stored_reset(fixture: &Fixture, execution: &ExecutionId) -> Option<UnixTime> {
    upstream_reset(&fixture.agents.store.state(), execution)
}

/// Report that the proxy of `execution` in `workspace` found its upstream
/// limited until `reset`, or answering again for none.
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

/// End the execution `id`, as once its wrapper leaves without restoring it.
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

/// Disk space left out of a restore's wait, as the restores of agents
/// asleep while the user is away leave it in their own tests.
const DISK_OFF: &str = "[machine.overload.disk]\nenabled = false\n";

#[tokio::test]
async fn a_rate_limit_retries_after_the_reset_its_error_states() {
    let fixture = Fixture::new().await;
    let (workspace, execution, _connection) = connected(&fixture, "agent").await;
    // An hour past any backoff of a first attempt.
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
    // Milliseconds read as seconds.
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
    // The proxy's report arrives first, as it does for Codex.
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

    // The agent's own report arrives first, as Claude's may.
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
    // A reset that has passed holds nothing back.
    upstream(&fixture, &other, &execution, Some(UnixTime::EPOCH)).await;
    assert_eq!(retry(&fixture, &other).await.unwrap().due_at, held.due_at);
    // Once the upstream answers again, a later failure backs off as its own.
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
    // The wrapper, with its proxy, may reattach.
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

/// An execution that ends with no restore of it waiting drops its retry.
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

/// A restore that leaves the queue after its execution ended, such as one
/// discarded or failed, drops the retry it has not delivered, which nothing
/// could deliver any longer.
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

/// A delivered retry stays when its restore leaves the queue, since the
/// turn it started runs on in a new execution.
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

/// A pending retry held past a reset waits a margin past it, keeping a
/// later due time and the later reset.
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

/// A retry is due once its time has come and while it is not delivered.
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

/// A due retry may be delivered to the execution it retries while that
/// runs the idle agent, or once its restore waits in the queue, and only
/// while the space's work is unfinished.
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

/// A retry that waits for its key, of an agent stopped while it waits, as
/// in #4491, is due only once the key lifts or the limit ends, and then
/// goes to the agent's queued restore.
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

/// A retry that waits for a limit's key is due a margin past the limit's
/// end, not after its backoff, and past a later reset the error stated; one
/// that waits for none backs off.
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

/// A failure reported again while its retry waits keeps that attempt and
/// the key it waits for, even with no limit of the key known now, such as
/// after a daemon restart.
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
