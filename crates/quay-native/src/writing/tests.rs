use quay_core::writes::Start;
use shoal_protocol::launches::StartTarget;

use super::launch;

#[test]
fn a_start_names_its_repository_branch_task_mode_and_agent() {
    let launch = launch(Start {
        repository: "r1".into(),
        branch: Some("fix-login".to_owned()),
        unsent_branch: None,
        task: "Fix the login".to_owned(),
        mode: Some("plan".into()),
        agent: Some("codex".parse().unwrap()),
    });
    assert!(matches!(&launch.target, Some(StartTarget::Repository(id)) if id == "r1"));
    assert_eq!(launch.branch.as_deref(), Some("fix-login"));
    assert_eq!(launch.task, ["Fix the login"]);
    assert_eq!(launch.mode, Some("plan".into()));
    assert_eq!(
        launch.agent.as_ref().map(|agent| agent.name()),
        Some("codex")
    );
}
