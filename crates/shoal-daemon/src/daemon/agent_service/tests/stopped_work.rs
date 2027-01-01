use crate::{
    config::permissions::{PermissionChange, PermissionsConfig},
    daemon::{
        scope::Caller,
        stopped_work::PermissionTargets,
        test_support::{chat, manager, repository},
    },
    protocol::SavedAgent,
};
use shoal_ids::execution_ids::ExecutionId;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::executions::TrackedAgent;
use shoal_protocol::space_names::SpaceSelector;

fn stopped_of(agents: &[SavedAgent]) -> PermissionTargets<'_> {
    PermissionTargets {
        agents,
        launches: &[],
    }
}

#[tokio::test]
async fn a_permission_change_changes_no_agent_when_one_is_refused() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "stopped".into(), None, None, None)
        .await
        .unwrap();
    let running = manager
        .create_workspace(&repo.id, "running".into(), None, None, None)
        .await
        .unwrap();
    let talk = chat(&manager, "talk", "chat", Some(&repo), None).await;
    manager.agents.end_executions(&*manager, &talk.id).await;
    let mut agents = Vec::new();
    for (space, name) in [
        (&workspace.id, "stopped"),
        (&talk.id, "talk"),
        (&running.id, "running"),
    ] {
        let execution = ExecutionId::from(format!("{name}-agent"));
        if name != "running" {
            let agent = TrackedAgent::named("claude");
            (manager
                .agents
                .seed_exited(&*manager, space, &execution, &agent))
            .await
            .unwrap();
        }
        agents.push(SavedAgent {
            workspace: SpaceSelector::id(space),
            execution,
        });
    }
    async fn stopped(manager: &crate::daemon::Manager, space: &SpaceId) -> PermissionsConfig {
        crate::daemon::test_support::last_sessions(manager, space).await[0].narrowing
    }
    let change = PermissionChange::assigned("merge=direct").unwrap();

    let changed = manager.agents.change_stopped_permissions(
        &*manager,
        stopped_of(&agents),
        &change,
        Caller::root(),
    );
    assert!(changed.await.is_err());
    assert_eq!(
        stopped(&manager, &talk.id).await,
        PermissionsConfig::default()
    );
    let giver = Caller::of_space(running.id.clone());
    let changed = manager.agents.change_stopped_permissions(
        &*manager,
        stopped_of(&agents[..2]),
        &change,
        &giver,
    );
    assert!(changed.await.is_err());
    assert_eq!(
        stopped(&manager, &workspace.id).await,
        PermissionsConfig::default()
    );
    (manager.agents.change_stopped_permissions(
        &*manager,
        stopped_of(&agents[..2]),
        &change,
        Caller::root(),
    ))
    .await
    .unwrap();
    assert_eq!(stopped(&manager, &workspace.id).await, change.set);
    assert_eq!(stopped(&manager, &talk.id).await, change.set);
}

#[tokio::test]
async fn saved_work_larger_than_a_frame_is_read_whole() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "long".into(), None, None, None)
        .await
        .unwrap();
    let argv = ["sh", "-c", &"x".repeat(2 * crate::protocol::MAX_FRAME)];
    (manager
        .agents
        .seed_stopped_command(&*manager, &workspace.id, &"long".into(), &argv))
    .await
    .unwrap();

    let method = serde_json::json!({"saved": {"space": workspace.id}});
    let pages = crate::daemon::tests::serve_pages(&manager, method).await;
    assert!(pages.len() > 1, "{}", pages.len());
    let pieces = pages.iter().flat_map(|page| page.as_array().unwrap());
    let json: String = pieces.map(|piece| piece.as_str().unwrap()).collect();
    let saved: shoal_protocol::saved::Saved = serde_json::from_str(&json).unwrap();
    assert_eq!(saved.commands[0].argv, argv);
}

#[tokio::test]
async fn a_chats_stopped_agent_is_its_saved_work() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let talk = chat(&manager, "talk", "chat", Some(&repo), None).await;
    let execution = ExecutionId::from("agent");
    (manager.agents.seed_stopping(
        &*manager,
        &talk.id,
        &execution,
        &TrackedAgent::named("claude"),
    ))
    .await
    .unwrap();

    let saved = manager
        .agents
        .saved_work(&*manager, &SpaceSelector::id(&talk.id))
        .await
        .unwrap();
    assert_eq!(saved.agents.len(), 1);
    assert_eq!(saved.agents[0].id, execution);
    let summaries = manager
        .agents
        .saved_summaries(&*manager, Caller::root())
        .await
        .unwrap();
    let summarized: Vec<_> = (summaries.iter())
        .map(|summary| (&summary.space, summary.unfinished))
        .collect();
    assert_eq!(summarized, [(&talk.id, true)]);
}
