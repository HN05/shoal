use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::execution_connection::registration::register;
use crate::execution_connection::tests::context;
use crate::stand_in::Fixture;

/// A fixture with a workspace whose agent's wrapper registered and exited
/// with code 1, proven stopped.
async fn exited_agent() -> (Fixture, SpaceId, Exiting, ExecutionEnd) {
    let fixture = Fixture::new().await;
    let space = fixture.workspace("work").await.id;
    let (agents, daemon) = (&fixture.agents, &*fixture.daemon);
    agents.end_executions(daemon, &space).await;
    let execution = register(agents, daemon, context(&space, Some("claude")))
        .await
        .map_err(|refusal| format!("{refusal:?}"))
        .unwrap()
        .execution;
    let exit = Exit {
        code: 1,
        error: None,
    };
    let exiting = Exiting {
        complete: true,
        ..Exiting::of(agents, &execution, Some((&exit, false)))
    };
    let end = agents.execution_end(&execution.id, execution.kind, Some(1), None);
    (fixture, space, exiting, end)
}

/// Record `exiting`'s end with its completion `end` in one write, running
/// none of its follow-ups.
async fn write_end(fixture: &Fixture, exiting: Exiting, end: ExecutionEnd) {
    let agents = &fixture.agents;
    let alerting = agents.alerting().await;
    let records = agents.records.clone();
    let _ = (agents.store)
        .write(move |tx| record(tx, (&*records, &alerting), exiting, None, &end))
        .await
        .unwrap();
}

/// The messages of the `AgentExited` alerts the store records about `space`.
fn exited_alerts(fixture: &Fixture, space: &SpaceId) -> Vec<String> {
    (fixture.user_alerts().into_iter())
        .filter(|(kind, about, _)| *kind == AlertKind::AgentExited && about.as_ref() == Some(space))
        .map(|(_, _, message)| message)
        .collect()
}

#[tokio::test]
async fn an_agents_exit_commits_its_alert_before_any_follow_up() {
    let (fixture, space, exiting, end) = exited_agent().await;
    write_end(&fixture, exiting, end).await;

    let exited = exited_alerts(&fixture, &space);
    assert_eq!(exited.len(), 1, "{exited:?}");
}

/// A restore that failed and queues again alerts in the end's write, and
/// the agent's exit sends no alert of its own.
#[tokio::test]
async fn a_requeued_failed_restore_commits_its_alert_instead_of_the_exit() {
    let (fixture, space, mut exiting, end) = exited_agent().await;
    let stopped = r#"{"agent":"claude","mode":"worker","stage":"stopped"}"#;
    (fixture.agents)
        .seed_saved_json(&*fixture.daemon, &space, &exiting.id, stopped)
        .await
        .unwrap();
    exiting.gated = true;
    exiting.ending.resuming = Some(decide::Resuming {
        restored_record: true,
    });
    write_end(&fixture, exiting, end).await;

    let exited = exited_alerts(&fixture, &space);
    assert_eq!(exited.len(), 1, "{exited:?}");
    assert!(
        exited[0].contains("its restore waits in the agent queue"),
        "{exited:?}"
    );
}

#[tokio::test]
async fn a_rolled_back_end_leaves_no_exit_alert() {
    let (fixture, _space, exiting, end) = exited_agent().await;
    let agents = &fixture.agents;
    let alerting = agents.alerting().await;
    let records = agents.records.clone();
    let written = (agents.store)
        .write(move |tx| -> Result<()> {
            let _ = record(tx, (&*records, &alerting), exiting, None, &end)?;
            anyhow::bail!("forced rollback")
        })
        .await;

    assert!(written.is_err());
    assert_eq!(fixture.user_alerts(), Vec::new());
}
