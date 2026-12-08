use anyhow::Result;
use shoal_protocol::acquirers::Acquirer;
use shoal_protocol::containers::ContainerRuntime;

use super::*;

/// The project of the workspace `w` in `state`, which the user holds.
fn project(state: ContainerState) -> Recorded {
    Recorded {
        project: ContainerProject {
            workspace_id: SpaceId::from("w"),
            project: "shoal-w".into(),
            runtime: ContainerRuntime::Docker,
            compose: "compose.yaml".into(),
            state,
            acquirer: Acquirer::User,
            reason: None,
            error: None,
        },
        for_agent: false,
    }
}

/// Projects as their records keep them, which take every part of their
/// shape.
pub(super) fn projects() -> Vec<StoredProject> {
    let projects = serde_json::json!([
        {
            "workspace_id": "work", "project": "shoal-work", "runtime": "docker",
            "state": "failed", "acquirer": {"kind": "user"}, "compose": "compose.yaml",
            "reason": "Run the API", "error": "port taken",
        },
        {
            "workspace_id": "other", "project": "shoal-other", "runtime": "podman",
            "state": "running", "acquirer": {"kind": "agent", "space_id": "other"},
            "for_agent": true, "compose": "compose.yaml",
        },
        {
            "workspace_id": "demo", "project": "shoal-demo", "runtime": "docker",
            "state": "starting", "acquirer": {"kind": "demo", "execution_id": "run"},
            "compose": "compose.yaml",
        },
        {
            "workspace_id": "stopping", "project": "shoal-stopping", "runtime": "docker",
            "state": "stopping", "acquirer": {"kind": "user"}, "compose": "compose.yaml",
        },
        {
            "workspace_id": "stopped", "project": "shoal-stopped", "runtime": "podman",
            "state": "stopped", "acquirer": {"kind": "user"}, "compose": "compose.yaml",
        },
    ]);
    serde_json::from_value(projects).unwrap()
}

fn agent() -> Acquirer {
    Acquirer::Agent {
        space_id: SpaceId::generate(),
    }
}

/// Record the project of the workspace `w` and move it to `state` as
/// Shoal does, returning it as read then.
fn recorded_in(db: &Write<'_>, state: ContainerState) -> Result<Recorded> {
    shoal_store::test_support::seeds::ready_workspace(db, "repo", "w", "main")?;
    record_starting(db, &project(ContainerState::Starting))?;
    match state {
        ContainerState::Starting => {}
        ContainerState::Stopping => record_stopping(db, &project(state))?,
        ContainerState::Stopped => stop(db)?,
        state => record_started(db, &project(state))?,
    }
    found(db)
}

/// Stop the project of the workspace `w` as a release does.
fn stop(db: &Write<'_>) -> Result<()> {
    record_stopping(db, &project(ContainerState::Stopping))?;
    record_stopped(db, &project(ContainerState::Stopped))
}

fn found(db: &Write<'_>) -> Result<Recorded> {
    Ok(find(&db.state(), &SpaceId::from("w")).expect("the project"))
}

#[test]
fn a_start_takes_the_place_of_a_project_that_does_not_run() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    recorded_in(db, ContainerState::Failed)?;
    let mut starting = project(ContainerState::Starting);
    starting.project.acquirer = agent();
    record_starting(db, &starting)?;
    assert_eq!(found(db)?.project, starting.project);
    Ok(())
}

#[test]
fn a_start_refuses_a_project_that_runs_since_it_was_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    recorded_in(db, ContainerState::Running)?;
    let mut starting = project(ContainerState::Starting);
    starting.project.acquirer = agent();
    let error = record_starting(db, &starting).unwrap_err().to_string();
    assert!(error.contains("are running"), "{error}");
    assert_eq!(found(db)?.project, project(ContainerState::Running).project);
    Ok(())
}

#[test]
fn a_start_takes_the_place_of_a_project_a_restart_left_stopping() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    recorded_in(db, ContainerState::Stopping)?;
    record_starting(db, &project(ContainerState::Starting))?;
    assert_eq!(found(db)?.project.state, ContainerState::Starting);
    Ok(())
}

#[test]
fn the_end_of_an_up_is_refused_once_a_release_stopped_the_project() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    recorded_in(db, ContainerState::Starting)?;
    stop(db)?;
    let error = (record_started(db, &project(ContainerState::Running)))
        .unwrap_err()
        .to_string();
    assert!(error.contains("became stopped"), "{error}");
    assert_eq!(found(db)?.project.state, ContainerState::Stopped);
    Ok(())
}

#[test]
fn a_renewal_refuses_a_project_stopped_since_it_was_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut renewed = recorded_in(db, ContainerState::Running)?;
    stop(db)?;
    renewed.project.acquirer = agent();
    let error = record_renewed(db, &renewed).unwrap_err().to_string();
    assert!(error.contains("are stopped"), "{error}");
    assert_eq!(found(db)?.project.acquirer, Acquirer::User);
    Ok(())
}

#[test]
fn a_stop_keeps_the_holder_until_it_records_the_project_stopped() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut running = recorded_in(db, ContainerState::Running)?;
    let holder = agent();
    running.project.acquirer = holder.clone();
    update(db, &running);
    running.project.state = ContainerState::Stopping;
    record_stopping(db, &running)?;
    let left = found(db)?.project;
    assert_eq!(
        (left.state, left.acquirer),
        (ContainerState::Stopping, holder)
    );
    Ok(())
}

#[test]
fn a_stop_refuses_a_project_another_path_stopped() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    recorded_in(db, ContainerState::Stopped)?;
    let error = (record_stopping(db, &project(ContainerState::Stopping)))
        .unwrap_err()
        .to_string();
    assert!(error.contains("are stopped"), "{error}");
    Ok(())
}

#[test]
fn the_end_of_a_stop_is_refused_once_the_project_started_again() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    recorded_in(db, ContainerState::Stopping)?;
    record_starting(db, &project(ContainerState::Starting))?;
    let error = (record_stopped(db, &project(ContainerState::Stopped)))
        .unwrap_err()
        .to_string();
    assert!(error.contains("became starting"), "{error}");
    assert_eq!(found(db)?.project.state, ContainerState::Starting);
    Ok(())
}

#[test]
fn a_change_of_holder_keeps_the_state_a_stop_recorded_since_it_was_read() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let mut read = recorded_in(db, ContainerState::Running)?;
    stop(db)?;
    read.project.acquirer = agent();
    update(db, &read);
    let left = found(db)?.project;
    assert_eq!(
        (left.state, left.acquirer),
        (ContainerState::Stopped, read.project.acquirer)
    );
    Ok(())
}
