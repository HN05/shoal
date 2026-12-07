use crate::spaces::priority::*;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_schedule::priority::Priority;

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
            (None, Caller::root()),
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
        parent: None,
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
