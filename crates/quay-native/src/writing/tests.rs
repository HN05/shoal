use quay_core::writes::Start;
use shoal_protocol::{config::modes::ModeName, launches::StartTarget, model::SpaceKind};

use super::launch;

fn start(environment: SpaceKind, branch: Option<&str>) -> Start {
    Start {
        repository: "r1".into(),
        environment,
        branch: branch.map(str::to_owned),
        task: "Fix the login".to_owned(),
    }
}

#[test]
fn a_workspace_starts_a_worker_on_its_branch() {
    let launch = launch(start(SpaceKind::Workspace, Some("fix-login")));
    assert!(matches!(&launch.target, Some(StartTarget::Repository(id)) if id == "r1"));
    assert_eq!(launch.branch.as_deref(), Some("fix-login"));
    assert_eq!(launch.mode, Some(ModeName::DEFAULT));
    assert_eq!(launch.task, ["Fix the login"]);
}

#[test]
fn a_chat_starts_in_chat_mode() {
    let launch = launch(start(SpaceKind::Chat, None));
    assert_eq!((launch.mode, launch.branch), (Some(ModeName::CHAT), None));
}
