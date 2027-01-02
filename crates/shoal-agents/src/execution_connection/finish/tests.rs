use shoal_ids::space_ids::SpaceId;

use super::*;
use crate::execution_connection::registration::register;
use crate::execution_connection::tests::context;
use crate::stand_in::Fixture;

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

async fn write_end(fixture: &Fixture, exiting: Exiting, end: ExecutionEnd) {
    let agents = &fixture.agents;
    let alerting = agents.alerting().await;
    let records = agents.records.clone();
    let _ = (agents.store)
        .write(move |tx| record(tx, (&*records, &alerting), exiting, None, &end))
        .await
        .unwrap();
}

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

/// Both where the restart had saved the agent already and where its exit came
/// first.
#[tokio::test]
async fn an_exit_that_crosses_a_fresh_restart_keeps_its_brief_and_no_conversation() {
    use crate::execution::recovery::SavedValue;
    use crate::model::AgentRestart;
    use crate::restarts::{answers, record};
    use crate::saved_agents::{cleared, rows, sessions};
    for saved in [true, false] {
        let (fixture, space, mut exiting, end) = exited_agent().await;
        exiting.ending.started = true;
        let id = exiting.id.clone();
        if saved {
            let stopped =
                r#"{"agent":"claude","mode":"worker","stage":"stopped","session":"conversation"}"#;
            (fixture.agents)
                .seed_saved_json(&*fixture.daemon, &space, &id, stopped)
                .await
                .unwrap();
        }
        let restart = AgentRestart {
            now: true,
            fresh: true,
            prompt: Some("Check disk usage".into()),
            ..AgentRestart::default()
        };
        let brief = restart.brief();
        let recorded = record::Recorded {
            space_id: space.clone(),
            execution: id.clone(),
            restart,
            asked_by: None,
            begun: false,
        };
        let begun = (fixture.agents.store)
            .write(move |tx| {
                let key = (&recorded.space_id, &recorded.execution);
                sessions::report(tx, key, &"conversation".into())?;
                let answers = answers::Answers::default();
                let request = (&answers, answers::Waiter::Request, Default::default());
                Ok(record::request(tx, &recorded, None, None, request)?.0)
            })
            .await
            .unwrap();
        assert!(matches!(begun, record::Taken::Begun(..)), "{begun:?}");
        write_end(&fixture, exiting, end).await;

        let state = fixture.agents.store.state();
        let kept = rows::of_execution(&state, &id).map(|(_, entry)| entry.value);
        let Some(SavedValue::LastSession(last)) = kept else {
            panic!("saved {saved}: expected a last session, not {kept:?}");
        };
        assert_eq!(last.session, None, "saved {saved}");
        assert_eq!(last.restart, brief, "saved {saved}");
        let listed = cleared::of_space(&state, &space);
        assert_eq!(listed.len(), 1, "saved {saved}: {listed:?}");
        assert_eq!(listed[0].session.as_str(), "conversation");
    }
}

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
