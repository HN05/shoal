use shoal_schedule::priority::Priority;

use crate::{list_status::ListStatus, test_support::pooled_task, time::UnixTime};

#[test]
fn a_renamed_or_reprioritized_task_carries_the_change_into_its_launch() {
    let task = pooled_task("pooled", 7, "laptop", (None, 10))
        .named("renamed".parse().unwrap())
        .at_priority(Priority::URGENT);
    let super::PooledWork::Start { launch, .. } = &task.work else {
        panic!("the pooled task is a start");
    };
    assert_eq!(
        (
            launch.name.as_ref().map(|name| name.as_str()),
            launch.priority
        ),
        (Some("renamed"), Some(Priority::URGENT))
    );
    assert_eq!(task.name.as_str(), "renamed");
}

#[test]
fn a_pooled_task_lists_as_a_queued_space_of_the_hub_that_works_its_issues() {
    let mut task = pooled_task("pooled", 7, "laptop", (None, 10));
    task.parent = Some("parent".to_owned().into());
    let listed = task.listed(&"hub".to_owned().into(), UnixTime::from_seconds(20));
    assert_eq!(listed.machine.as_str(), "hub");
    assert_eq!(listed.space.number, 7);
    assert_eq!(listed.space.status, ListStatus::Queued);
    assert_eq!(
        listed.space.parent.as_ref().map(|id| id.as_str()),
        Some("parent")
    );
    assert!(listed.space.works);
}
