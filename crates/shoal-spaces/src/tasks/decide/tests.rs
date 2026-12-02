use super::*;

#[test]
fn a_seed_build_records_a_space_named_for_it() {
    let name = recording(SpaceTask::SeedBuild, false).unwrap();
    assert_eq!(name.as_str(), "seed build");
}

#[test]
fn a_repository_being_removed_records_no_task_space() {
    assert!(recording(SpaceTask::SeedBuild, true).is_err());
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
