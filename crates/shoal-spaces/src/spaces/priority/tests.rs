use crate::spaces::priority::*;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_protocol::priority::Priority;

/// A workspace at a commit records the priority its creation asks for.
#[tokio::test]
async fn a_workspace_at_a_commit_records_the_priority_it_is_given() {
    use shoal_protocol::protocol::{CommitStart, CreationOptions};
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let options = CreationOptions {
        priority: Some(Priority::URGENT),
        ..Default::default()
    };

    let workspace = manager
        .spaces
        .create_commit_workspace(
            &*manager,
            (&repo.id).into(),
            (shoal_ids::space_ids::SpaceId::root(), Caller::root()),
            CommitStart::Revision(None),
            options,
        )
        .await
        .unwrap();

    let id = workspace.id.clone();
    let stored = current(&manager.store.state(), &id);
    assert_eq!(stored, Priority::URGENT);
}

#[tokio::test]
async fn a_chat_started_with_a_priority_records_it() {
    let manager = Fixture::new().await;
    let new = crate::chats::NewSpaceRecord {
        pooled: None,
        priority: Some(Priority::URGENT),
        disposable: false,
        name: "urgent".into(),
        agent: "claude".into(),
        mode: "chat".into(),
        narrowing: Default::default(),
        origin: None,
        parent: shoal_ids::space_ids::SpaceId::root(),
    };
    let chat = manager
        .spaces
        .record_space_without_worktree(&*manager, None, new)
        .await
        .unwrap();
    let stored = current(&manager.store.state(), &chat.id);
    assert_eq!(stored, Priority::URGENT);
}

/// Priorities as their records keep them.
pub(super) fn priorities() -> Vec<StoredPriority> {
    let priorities = serde_json::json!([
        {"space_id": "space-0", "priority": 75},
        {"space_id": "space-1", "priority": 0},
    ]);
    serde_json::from_value(priorities).unwrap()
}

/// The caller acting in the space `id` for its agent.
fn agent_of(id: &shoal_ids::space_ids::SpaceId) -> crate::scope::Caller {
    crate::scope::Caller {
        space_id: id.clone(),
        execution: None,
        granted: None,
        access: shoal_daemon_base::callers::Access::Full,
        vouched: None,
        device: None,
    }
}

/// A registered repository with the chat `top`.
async fn top_chat(manager: &Fixture) -> (crate::model::Repository, crate::model::Space) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager.register_repository(checkout.to_str().unwrap().into(), None, None);
    let repo = repo.await.unwrap();
    let top = manager.chat("top", "chat", Some(&repo), None).await;
    (repo, top)
}

#[tokio::test]
async fn a_scoped_caller_gives_at_most_its_own_spaces_priority() {
    use crate::scope::Caller;
    use shoal_protocol::space_names::SpaceSelector;
    let manager = Fixture::new().await;
    let (repo, top) = top_chat(&manager).await;
    let child = manager.spaces.create_workspace_below(
        &*manager,
        repo.id.clone().into(),
        "child".into(),
        None,
        Default::default(),
        top.id.clone(),
    );
    let child = child.await.unwrap();
    let master = manager.chat("master", "orchestrate", None, None).await;
    let selector = SpaceSelector::id(&child.id);
    let set = async |caller: &Caller, selector: &SpaceSelector, priority| {
        manager
            .spaces
            .set_space(
                &*manager,
                caller,
                selector,
                shoal_protocol::protocol::SpaceChange::priority(priority),
            )
            .await
    };

    // The parent's own priority is the default, below urgent.
    assert!(
        set(&agent_of(&top.id), &selector, Priority::URGENT)
            .await
            .is_err()
    );
    set(&agent_of(&top.id), &selector, Priority::LOW)
        .await
        .unwrap();
    // The user and a master session give any value.
    set(Caller::root(), &selector, Priority::URGENT)
        .await
        .unwrap();
    assert_eq!(manager.spaces.space_priority(&child.id), Priority::URGENT);
    set(Caller::root(), &SpaceSelector::id(&top.id), Priority::LOW)
        .await
        .unwrap();
    let highest = Priority::try_from(100).unwrap();
    set(&agent_of(&master.id), &selector, highest)
        .await
        .unwrap();
    assert_eq!(current(&manager.store.state(), &child.id), highest);
}

#[tokio::test]
async fn a_scoped_caller_that_names_no_priority_gives_its_own_when_lower() {
    use shoal_protocol::space_names::SpaceSelector;
    let manager = Fixture::new().await;
    let (_, top) = top_chat(&manager).await;
    let caller = agent_of(&top.id);
    let given = |caller| manager.spaces.given_priority(&*manager, caller, None);
    assert_eq!(given(&caller).await.unwrap(), None);
    let top_selector = SpaceSelector::id(&top.id);
    let lowered = manager.spaces.set_space(
        &*manager,
        crate::scope::Caller::root(),
        &top_selector,
        shoal_protocol::protocol::SpaceChange::priority(Priority::LOW),
    );
    lowered.await.unwrap();
    assert_eq!(given(&caller).await.unwrap(), Some(Priority::LOW));
    assert_eq!(given(crate::scope::Caller::root()).await.unwrap(), None);
}
