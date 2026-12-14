use quay_core::{
    starts::{StartItem, TitledItem},
    writes::Start,
};
use shoal_protocol::{
    forge::items::reference::ItemInput,
    launches::{ItemChoice, StartTarget},
};

use super::launch;

#[test]
fn a_start_on_an_item_without_a_task_leaves_the_task_to_the_item() {
    let launch = launch(Start {
        repository: "r1".into(),
        branch: None,
        unsent_branch: None,
        task: String::new(),
        mode: None,
        agent: None,
        item: Some(TitledItem {
            item: StartItem::Issue(42),
            title: "Login fails".to_owned(),
        }),
    });
    assert_eq!(launch.issue, Some(ItemChoice::Named(ItemInput::Number(42))));
    assert!(launch.task.is_empty(), "{:?}", launch.task);
}

#[test]
fn a_start_names_its_repository_branch_task_mode_and_agent() {
    let launch = launch(Start {
        repository: "r1".into(),
        branch: Some("fix-login".to_owned()),
        unsent_branch: None,
        task: "Fix the login".to_owned(),
        mode: Some("plan".into()),
        agent: Some("codex".parse().unwrap()),
        item: None,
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
