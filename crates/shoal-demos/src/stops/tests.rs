use std::collections::BTreeMap;

use shoal_protocol::demos::Launch;

use super::*;
use crate::stand_in::Fixture;

pub(super) fn due_stops() -> Vec<DueStop> {
    vec![DueStop {
        execution_id: ExecutionId::from("execution-0"),
        workspace_id: SpaceId::from("work"),
    }]
}

fn launch(id: &str, name: &str) -> Launch {
    Launch {
        id: id.into(),
        name: name.into(),
        preset: None,
        open: None,
        scheme: None,
        viewer_command: None,
        environment: BTreeMap::new(),
        origin: shoal_terminal::sessions::Origin::created(
            shoal_terminal::sessions::HostName::Zmx,
            format!("session-{id}"),
        ),
    }
}

async fn planned(fixture: &Fixture, workspace: &SpaceId) -> Planned {
    let workspace = workspace.clone();
    (fixture.demos.store)
        .write(move |tx| plan(tx, &workspace))
        .await
        .unwrap()
}

/// As the execution's end removes it, with its demo.
async fn end_execution(fixture: &Fixture, execution: &ExecutionId) {
    let execution = execution.clone();
    (fixture.demos.store)
        .write(move |tx| shoal_store::test_support::seeds::ended_execution(tx, &execution))
        .await
        .unwrap();
}

fn due_executions(fixture: &Fixture) -> Vec<ExecutionId> {
    let mut due: Vec<_> = (due(&fixture.demos.store.state()).into_iter())
        .map(|stop| stop.execution_id)
        .collect();
    due.sort();
    due
}

#[tokio::test]
async fn a_plan_records_a_stop_of_each_demo_of_its_workspace_alone() {
    let fixture = Fixture::new().await;
    let (first, second) = (
        fixture.workspace("first").await,
        fixture.workspace("second").await,
    );
    let site = fixture.demo(&first.id, launch("site", "site")).await;
    let tui = fixture.demo(&first.id, launch("tui", "tui")).await;
    fixture.demo(&second.id, launch("other", "site")).await;

    drop(planned(&fixture, &first.id).await);

    let mut expected = vec![site.execution_id, tui.execution_id];
    expected.sort();
    assert_eq!(due_executions(&fixture), expected);
    assert!(fixture.asked_to_stop().is_empty());
}

#[tokio::test]
async fn running_a_plan_stops_its_demos_and_ends_their_stops() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let site = fixture.demo(&workspace.id, launch("site", "site")).await;
    let planned = planned(&fixture, &workspace.id).await;

    (fixture.demos.run_stops(&*fixture.daemon, planned))
        .await
        .unwrap();

    assert_eq!(fixture.asked_to_stop(), [site.execution_id]);
    assert!(due_executions(&fixture).is_empty());
}

#[tokio::test]
async fn a_resume_runs_the_stops_a_restart_left_and_spares_a_later_demo_of_the_name() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let ended = fixture.demo(&workspace.id, launch("site", "site")).await;
    let left = fixture.demo(&workspace.id, launch("tui", "tui")).await;
    // As a crash right after the commit leaves the plan.
    drop(planned(&fixture, &workspace.id).await);
    end_execution(&fixture, &ended.execution_id).await;
    let later = fixture.demo(&workspace.id, launch("later", "site")).await;

    fixture.demos.resume_stops(&*fixture.daemon).await;

    assert_eq!(fixture.asked_to_stop(), [left.execution_id]);
    assert!(due_executions(&fixture).is_empty());
    let running = crate::records::list(&fixture.demos.store.state(), Some(&workspace.id));
    let running: Vec<_> = running.into_iter().map(|demo| demo.execution_id).collect();
    assert!(running.contains(&later.execution_id), "{running:?}");
}

#[tokio::test]
async fn a_stop_that_ended_meanwhile_runs_no_more() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let site = fixture.demo(&workspace.id, launch("site", "site")).await;
    let planned = planned(&fixture, &workspace.id).await;
    // As a resume that ran it first.
    fixture.demos.resume_stops(&*fixture.daemon).await;

    (fixture.demos.run_stops(&*fixture.daemon, planned))
        .await
        .unwrap();

    assert_eq!(fixture.asked_to_stop(), [site.execution_id]);
}

#[tokio::test]
async fn a_resume_repeats_a_stop_whose_end_a_restart_lost() {
    let fixture = Fixture::new().await;
    let workspace = fixture.workspace("first").await;
    let site = fixture.demo(&workspace.id, launch("site", "site")).await;
    drop(planned(&fixture, &workspace.id).await);
    // As a stop that ran before the crash, with its end unrecorded.
    let asked = vec![site.execution_id.clone()];
    (fixture
        .demos
        .stop_executions(&*fixture.daemon, asked, EndCause::DemoStop))
    .await
    .unwrap();

    fixture.demos.resume_stops(&*fixture.daemon).await;

    let asked = fixture.asked_to_stop();
    assert_eq!(asked, [site.execution_id.clone(), site.execution_id]);
    assert!(due_executions(&fixture).is_empty());
}
