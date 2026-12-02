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

/// Projects as their rows keep them.
pub(super) fn projects() -> Vec<StoredProject> {
    vec![
        StoredProject {
            compose: "compose.yaml".into(),
            acquirer_id: SpaceId::ROOT.into(),
            reason: Some("Run the API".into()),
            error: Some("port taken".into()),
        },
        StoredProject {
            compose: "compose.yaml".into(),
            acquirer_id: "work".into(),
            reason: None,
            error: None,
        },
    ]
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
        ContainerState::Stopped => record_released(db, &project(state))?,
        state => record_started(db, &project(state))?,
    }
    found(db)
}

fn found(db: &Write<'_>) -> Result<Recorded> {
    Ok(find(db, &SpaceId::from("w"))?.expect("the project"))
}

#[test]
fn a_start_takes_the_place_of_a_project_that_does_not_run() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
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
    let db = &shoal_store::test_support::write(&mut db)?;
    recorded_in(db, ContainerState::Running)?;
    let mut starting = project(ContainerState::Starting);
    starting.project.acquirer = agent();
    let error = record_starting(db, &starting).unwrap_err().to_string();
    assert!(error.contains("are running"), "{error}");
    assert_eq!(found(db)?.project, project(ContainerState::Running).project);
    Ok(())
}

#[test]
fn the_end_of_an_up_is_refused_once_a_release_stopped_the_project() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    recorded_in(db, ContainerState::Starting)?;
    record_released(db, &project(ContainerState::Stopped))?;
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
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut renewed = recorded_in(db, ContainerState::Running)?;
    record_released(db, &project(ContainerState::Stopped))?;
    renewed.project.acquirer = agent();
    let error = record_renewed(db, &renewed).unwrap_err().to_string();
    assert!(error.contains("are stopped"), "{error}");
    assert_eq!(found(db)?.project.acquirer, Acquirer::User);
    Ok(())
}

#[test]
fn a_release_leaves_a_project_another_path_stopped_as_that_path_left_it() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    let mut failed = recorded_in(db, ContainerState::Failed)?;
    let holder = agent();
    failed.project.acquirer = holder.clone();
    update(db, &failed)?;
    record_failed_stopped(db, &SpaceId::from("w"))?;
    record_released(db, &project(ContainerState::Stopped))?;
    let left = found(db)?.project;
    assert_eq!(
        (left.state, left.acquirer),
        (ContainerState::Stopped, holder)
    );
    Ok(())
}

#[test]
fn stopping_failed_containers_refuses_a_project_started_again() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    recorded_in(db, ContainerState::Failed)?;
    record_starting(db, &project(ContainerState::Starting))?;
    let error = (record_failed_stopped(db, &SpaceId::from("w")))
        .unwrap_err()
        .to_string();
    assert!(error.contains("became starting"), "{error}");
    assert_eq!(found(db)?.project.state, ContainerState::Starting);
    Ok(())
}

#[test]
fn stopping_failed_containers_leaves_a_project_a_release_stopped() -> Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db)?;
    recorded_in(db, ContainerState::Failed)?;
    record_released(db, &project(ContainerState::Stopped))?;
    record_failed_stopped(db, &SpaceId::from("w"))?;
    assert_eq!(found(db)?.project.state, ContainerState::Stopped);
    Ok(())
}
