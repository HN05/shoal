use quay_core::writes::Start;
use shoal_protocol::launches::StartTarget;

use super::launch;

#[test]
fn a_start_names_its_repository_branch_and_task_and_leaves_the_rest_to_the_daemon() {
    let launch = launch(Start {
        repository: "r1".into(),
        branch: Some("fix-login".to_owned()),
        task: "Fix the login".to_owned(),
    });
    assert!(matches!(&launch.target, Some(StartTarget::Repository(id)) if id == "r1"));
    assert_eq!(launch.branch.as_deref(), Some("fix-login"));
    assert_eq!(launch.task, ["Fix the login"]);
    assert_eq!(launch.mode, None);
    assert!(launch.needs_this_machine);
}
