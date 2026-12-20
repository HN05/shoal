use shoal_agents::keep_awake::{Work, contributions::Following};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_store::test_support::seeds;

use crate::{
    daemon::{
        Manager,
        test_support::{manager, repository},
    },
    state::AgentState,
};

/// Whether agents have work, as `following` keeps it, which a full read
/// of every space must match.
async fn has_work(manager: &Manager, following: &mut Following) -> bool {
    let agents = &manager.agents;
    let kept = following.current(agents).await.unwrap().clone();
    let full = Following::new(agents)
        .current(agents)
        .await
        .unwrap()
        .clone();
    assert_eq!(kept, full);
    kept.has(Work::TurnsAndWatches)
}

async fn watch_pr(manager: &Manager, workspace: &crate::model::Workspace) {
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_links::pr::record::put_json(
                db,
                &id,
                serde_json::from_str(r#"{"urls":["https://example.com/o/r/pulls/1"]}"#)?,
            )?;
            Ok(())
        })
        .await
        .unwrap();
}

async fn workspace(manager: &Manager, temp: &tempfile::TempDir) -> crate::model::Workspace {
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap()
}

async fn report(manager: &Manager, workspace: &crate::model::Workspace, state: AgentState) {
    manager
        .agents
        .set_agent_state(
            manager,
            &SpaceSelector::id(&workspace.id),
            state,
            None,
            None,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn an_idle_agent_has_work_while_its_watched_pr_is_open() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let workspace = workspace(&manager, &temp).await;
    report(&manager, &workspace, AgentState::Idle).await;
    watch_pr(&manager, &workspace).await;
    // A PR no poll has seen yet is open.
    assert!(has_work(&manager, &mut following).await);
    use crate::forge::updates::SnapshotState;
    for (state, work) in [(SnapshotState::Open, true), (SnapshotState::Merged, false)] {
        let id = workspace.id.clone();
        let mut snapshot = shoal_forge::updates::Snapshot::default();
        snapshot.adopt_state(Some(state));
        manager
            .store
            .write(move |tx| {
                let url = "https://example.com/o/r/pulls/1";
                shoal_links::wait::background::save_observation(tx, &id, url, &snapshot)
            })
            .await
            .unwrap();
        assert_eq!(has_work(&manager, &mut following).await, work, "{state}");
    }
    // An agent waiting for the user cannot take the PR's activity.
    report(&manager, &workspace, AgentState::Waiting).await;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            let url = "https://example.com/o/r/pulls/1".to_owned();
            shoal_links::records::forget_activity(db, &id, &[url]);
            Ok(())
        })
        .await
        .unwrap();
    assert!(!has_work(&manager, &mut following).await);
}

#[tokio::test]
async fn an_idle_agent_has_work_from_a_child_without_its_own_agent() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let parent = workspace(&manager, &temp).await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    report(&manager, &parent, AgentState::Idle).await;
    watch_pr(&manager, &child).await;
    assert!(has_work(&manager, &mut following).await);
    // Once the child reports its own agent, that agent receives the PR.
    report(&manager, &child, AgentState::Waiting).await;
    assert!(!has_work(&manager, &mut following).await);
}

/// Record the space `child` below `parent`.
async fn place_below(manager: &Manager, child: &SpaceId, parent: &SpaceId) {
    let (child, parent) = (child.clone(), parent.clone());
    (manager.store)
        .write(move |tx| seeds::parent(tx, &child, &parent))
        .await
        .unwrap();
}

#[tokio::test]
async fn a_childs_pr_reaches_the_agent_above_it_until_it_moves_or_goes() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let parent = workspace(&manager, &temp).await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&parent.id),
            "child".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    report(&manager, &parent, AgentState::Idle).await;
    watch_pr(&manager, &child).await;
    assert!(has_work(&manager, &mut following).await);
    place_below(&manager, &child.id, &SpaceId::root()).await;
    assert!(!has_work(&manager, &mut following).await);
    place_below(&manager, &child.id, &parent.id).await;
    assert!(has_work(&manager, &mut following).await);
    let id = child.id.clone();
    (manager.store)
        .write(move |tx| seeds::forget_space(tx, &id))
        .await
        .unwrap();
    assert!(!has_work(&manager, &mut following).await);
}

#[tokio::test]
async fn a_chats_agent_has_work_as_a_workspaces_does() {
    let (temp, manager) = manager().await;
    let mut following = Following::new(&manager.agents);
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    for (state, work) in [(AgentState::Working, true), (AgentState::Idle, false)] {
        manager
            .agents
            .set_agent_state(&*manager, &SpaceSelector::id(&chat.id), state, None, None)
            .await
            .unwrap();
        assert_eq!(has_work(&manager, &mut following).await, work, "{state}");
    }
}
