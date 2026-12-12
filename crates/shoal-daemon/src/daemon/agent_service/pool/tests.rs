use shoal_protocol::placement::snapshot::AgentStart;

use super::*;
use crate::daemon::test_support::{configure, manager, repository};

/// A start pooled on an issue labelled `hotfix`, which names no mode.
fn labelled_start() -> PooledTask {
    let mut task = shoal_protocol::test_support::pooled_task("start", 4, "laptop", (None, 10));
    task.request.agent = Some(AgentStart {
        labels: vec!["hotfix".into()],
        ..AgentStart::default()
    });
    task.work = PooledWork::Start {
        launch: Box::new(shoal_protocol::launches::Launch {
            target: Some("https://forge.example/o/r/issues/7".parse().unwrap()),
            ..Default::default()
        }),
        caller: shoal_protocol::hub::routing::Vouched::User,
    };
    task
}

#[tokio::test]
async fn a_pooled_start_takes_the_mode_its_labels_call_for_under_this_machine_s_modes() {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let registered = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let task = labelled_start();
    let mode = manager.offered_mode(&task, Some(&registered.id)).await;
    assert_eq!(mode, None);
    configure(
        &manager,
        "[modes.hotfix]\nworktree = true\nlabel = \"hotfix\"\n",
    )
    .await;
    let mode = manager.offered_mode(&task, Some(&registered.id)).await;
    assert_eq!(mode, Some(ModeName::from("hotfix")));
}
