use anyhow::{Result, bail};

use super::*;
use crate::executions::stopping::{Save, StopPolicy, StopRequest};
use crate::protocol::timing;

/// A hang guard, not a deadline: the awaited step has already begun.
async fn bounded<T>(future: impl std::future::Future<Output = T>) -> T {
    tokio::time::timeout(std::time::Duration::from_secs(60), future)
        .await
        .expect("an execution step hung")
}

#[tokio::test]
async fn stopping_allows_the_child_stop_and_completion_budgets() -> Result<()> {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("execution").await;
    let mut running = (fixture.agents)
        .begin_execution(
            daemon,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await?;
    // Pause only after fixture setup, which uses real subprocesses.
    tokio::time::pause();
    let request = StopRequest::manual();
    let stopping = fixture.agents.stop_executions(
        daemon,
        &workspace.id,
        StopPolicy::RequireCompleteProof,
        &request,
    );
    tokio::pin!(stopping);
    tokio::select! {
        biased;
        result = &mut stopping => bail!("stop ended before notification: {result:?}"),
        changed = running.stop.wait_for(|stop| *stop) => { changed?; }
    }

    // A connected wrapper may spend its grace stopping the child, then the
    // completion budget awaiting the daemon's survivor cleanup and inventories.
    tokio::time::advance(timing::EXECUTION_STOP_GRACE + timing::COMPLETION_ACK_TIMEOUT).await;
    tokio::select! {
        biased;
        result = &mut stopping => bail!("stop ended during valid completion work: {result:?}"),
        changed = running.stop.changed() => { changed?; }
    }
    let verifying = ExecutionState::Verifying;
    (fixture
        .agents
        .record_completion_step(&running.plan.id, verifying))
    .await;
    (fixture.agents)
        .finish_execution_after_scan(
            daemon,
            running.plan.id,
            ExecutionKind::Command,
            Some(0),
            Some(Ok(process::Scan::default())),
        )
        .await?;
    stopping.await?;
    Ok(())
}

/// Register a command in `workspace` whose wrapper stops with the daemon
/// when `stops_with_daemon`, else reattaches.
async fn command(
    fixture: &Fixture,
    workspace: &SpaceId,
    stops_with_daemon: bool,
) -> Result<StartedExecution> {
    let request = ExecutionRequest {
        stops_with_daemon,
        ..ExecutionRequest::default()
    };
    (fixture.agents)
        .begin_execution_placed(
            &*fixture.daemon,
            &SpaceSelector::id(workspace),
            None,
            ExecutionKind::Command,
            Caller::root(),
            request,
        )
        .await
}

#[tokio::test]
async fn shutdown_stops_connected_executions_and_refuses_new_ones() {
    let fixture = Fixture::new().await;
    let daemon = &*fixture.daemon;
    let workspace = fixture.workspace("execution").await;
    let mut running = command(&fixture, &workspace.id, true).await.unwrap();
    let id = running.plan.id.clone();
    let shutdown = tokio::spawn({
        let agents = fixture.agents.clone();
        let daemon = fixture.daemon.clone();
        async move { agents.stop_for_shutdown(&*daemon).await }
    });
    bounded(running.stop.wait_for(|stop| *stop)).await.unwrap();
    let request = fixture.agents.stop_request(&id).await;
    assert!(request.is_some_and(|request| request.save == Save::Everything));
    command(&fixture, &workspace.id, true).await.unwrap_err();
    (fixture.agents)
        .finish_execution(daemon, id, ExecutionKind::Command, Some(0))
        .await
        .unwrap();
    bounded(shutdown).await.unwrap();
}

#[tokio::test]
async fn shutdown_leaves_no_stop_for_a_wrapper_that_reattaches() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("execution").await;
    let mut running = command(&fixture, &workspace.id, false).await.unwrap();
    let id = running.plan.id.clone();
    let shutdown = tokio::spawn({
        let agents = fixture.agents.clone();
        let daemon = fixture.daemon.clone();
        async move { agents.stop_for_shutdown(&*daemon).await }
    });
    bounded(running.stop.wait_for(|stop| *stop)).await.unwrap();
    assert_eq!(fixture.agents.stop_request(&id).await, None);
    fixture.agents.detach_execution(&*fixture.daemon, &id).await;
    let stopping = bounded(shutdown).await.unwrap();
    assert!(stopping.is_empty(), "{stopping:?}");
}

#[tokio::test]
async fn closing_registrations_wakes_a_reservation_wait_without_a_store_write() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("updating").await;
    fixture
        .set_state(&workspace.id, crate::state::WorkspaceState::Updating, None)
        .await;
    let agents = &fixture.agents;
    let mut waiting = std::pin::pin!(agents.await_unreserved(&*fixture.daemon, &workspace.id));
    let wakes = shoal_store::test_support::watches::poll_pending(waiting.as_mut());

    agents.executions().close().await;
    assert_eq!(wakes.count(), 1);
    let error = bounded(waiting).await.unwrap_err();
    assert!(error.to_string().contains("shutting down"), "{error:#}");
}
