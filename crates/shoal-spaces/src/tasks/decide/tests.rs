use super::*;

#[test]
fn a_repository_being_removed_records_no_task_space() {
    assert!(recording(true).is_err());
}

#[test]
fn a_tasks_end_removes_its_space() {
    let id = SpaceId::generate();
    let removal = removal(Some(Some(SpaceTask::SeedBuild)), &id).unwrap();
    assert_eq!(removal, Removal::Remove);
}

#[test]
fn a_tasks_end_leaves_a_space_that_is_gone() {
    assert_eq!(removal(None, &SpaceId::generate()).unwrap(), Removal::Gone);
}

#[test]
fn a_tasks_end_refuses_a_space_of_no_task() {
    assert!(removal(Some(None), &SpaceId::generate()).is_err());
}

#[test]
fn a_restart_removes_only_task_spaces() {
    let (task, chat) = (SpaceId::generate(), SpaceId::generate());
    let spaces = vec![(chat, None), (task.clone(), Some(SpaceTask::SeedBuild))];
    assert_eq!(leftovers(spaces), vec![task]);
}

#[test]
fn a_job_that_leaves_unclaimed_removes_its_space() {
    let removal = job_removal(Some(Some(SpaceTask::CiJob)));
    assert_eq!(removal, Removal::Remove);
}

#[test]
fn a_job_that_leaves_keeps_the_workspace_its_claim_made() {
    assert_eq!(job_removal(Some(None)), Removal::Gone);
    assert_eq!(job_removal(None), Removal::Gone);
}
