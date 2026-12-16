use crate::model::RemovedSpace;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_ids::space_ids::SpaceId;

use crate::removal::{InspectionPolicy, UnsavedWork};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_converted_workspace_keeps_its_record_beside_the_chat_it_became() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    let converted = crate::conversions::pending::ConvertedChat {
        agent: "claude".into(),
        execution: shoal_ids::execution_ids::ExecutionId::generate(),
        origin: None,
        mode: crate::model::chat_mode(),
        narrowing: Default::default(),
    };
    (manager
        .spaces
        .convert_worktree_to_chat(&*manager, &workspace.id, &converted))
    .await
    .unwrap();
    let chat = SpaceSelector::id(&workspace.id);
    manager
        .spaces
        .remove_selected(
            &*manager,
            &chat,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();

    // Each record has its own ID: the chat the workspace's, the workspace
    // a new one. Its checkpoints stay its worktree's.
    let removed = manager.spaces.removed_spaces().await.unwrap();
    let ids = |kind: fn(&RemovedSpace) -> bool| -> Vec<SpaceId> {
        (removed.iter().filter(|removed| kind(removed)))
            .map(|removed| removed.space_id.clone())
            .collect()
    };
    assert_eq!(
        ids(|removed| removed.worktree.is_none()),
        std::slice::from_ref(&workspace.id)
    );
    let workspaces = ids(|removed| removed.worktree.is_some());
    let [record] = workspaces.as_slice() else {
        panic!("{removed:?}");
    };
    let record = record.clone();
    let owner = record.clone();
    let state = manager.store.state();
    let kept = (removed.iter().find(|removed| removed.space_id == owner))
        .and_then(|removed| removed.worktree.as_ref())
        .map(|kept| kept.checkpoint.worktree_id.clone())
        .unwrap();
    let checkpoints = crate::workspace::checkpoints::rows::of_worktree(&state, &kept);
    assert_eq!(checkpoints.len(), 1);

    let restored = manager
        .spaces
        .restore_space(&*manager, &chat, None, Caller::root())
        .await
        .unwrap();
    assert!(restored.space.worktree().is_none(), "{restored:?}");
    // The workspace restores beside the chat, under its record's ID.
    let restored = (manager.spaces.restore_space(
        &*manager,
        &SpaceSelector::id(&record),
        None,
        Caller::root(),
    ))
    .await
    .unwrap();
    assert!(restored.space.worktree().is_some(), "{restored:?}");
    assert_eq!(restored.space.id, record);
    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
}

/// A record with `fields`, removed by hand and kept long.
fn removed(id: &str, fields: serde_json::Value) -> RemovedSpace {
    let mut record = serde_json::json!({
        "workspace_id": id, "repository_id": "repo", "name": id,
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "parent": shoal_protocol::model::SpaceRef::root(),
        "cause": "manual", "removed_at": 1, "expires_at": 4_000_000_000_i64,
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(fields.as_object().unwrap().clone());
    serde_json::from_value(record).unwrap()
}

#[test]
fn removal_records_round_trip_through_core_s_record_and_their_own() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let tx = shoal_store::test_support::write_with(&mut db, crate::migrations::TESTED)?;
    let repository = shoal_protocol::test_support::repository("repo", std::path::Path::new("/r"));
    shoal_store::test_support::seeds::repository(&tx, &repository)?;
    let checkpoint = serde_json::json!({
        "worktree_id": "work", "repository_id": "repo", "number": 2, "cause": "removal",
        "branch": "fix", "head": "a".repeat(40), "commit": "a".repeat(40),
        "files_omitted": false, "created_at": 1, "expires_at": 4_000_000_000_i64,
    });
    let workspace = removed(
        "work",
        serde_json::json!({"worktree": {"checkpoint": checkpoint, "branch": "fix"}}),
    );
    let chat = removed("chat", serde_json::json!({"mode": "chat"}));
    super::record(&tx, &workspace);
    super::record(&tx, &chat);
    tx.commit()?;

    let read = shoal_store::test_support::read_with(&db, crate::migrations::TESTED)?;
    let state = read.state();
    for record in [&workspace, &chat] {
        let found = super::find(state, &record.space_id);
        assert_eq!(found.as_ref(), Some(record));
    }
    let worktree = |id: &str| shoal_ids::worktree_ids::WorktreeId::from(id.to_owned());
    assert!(super::keeps_worktree(state, &worktree("work")));
    assert!(!super::keeps_worktree(state, &worktree("chat")));
    let bodies: Vec<serde_json::Value> = (state.all::<super::RemovalKind>())
        .map(serde_json::to_value)
        .collect::<serde_json::Result<_>>()?;
    let [chat, workspace] = bodies.as_slice() else {
        panic!("{bodies:?}");
    };
    for core in ["workspace_id", "repository_id", "expires_at"] {
        assert!(workspace.get(core).is_none(), "{workspace}");
    }
    assert_eq!(workspace["name"], "work", "{workspace}");
    assert_eq!(chat["mode"], "chat", "{chat}");
    let core = shoal_store::removed_spaces::removed(state, &SpaceId::from("work")).unwrap();
    assert_eq!(
        core.repository_id.as_ref().map(|id| id.as_str()),
        Some("repo")
    );
    Ok(())
}

/// The number each thread of the space `id` is numbered in, `None` for an
/// unnumbered one, by the thread's ID.
async fn thread_numbers(manager: &Fixture, id: &SpaceId) -> Vec<Option<u32>> {
    let id = id.clone();
    (manager.store)
        .read(move |read| shoal_coordination::test_support::thread_numbers(read, &id))
        .await
        .unwrap()
}

/// The number the space `id` has now.
async fn space_number(manager: &Fixture, id: &SpaceId) -> u32 {
    let number = shoal_store::spaces::number(&manager.store.state(), id);
    number.unwrap().get()
}

/// A chat without a repository that asked the user a question, then was
/// removed with a removal record.
async fn removed_chat(manager: &Fixture) -> SpaceId {
    let chat = manager.chat("talk", "chat", None, None).await;
    manager.ask(&chat.id, "Which database?").await;
    (manager.spaces.remove_selected(
        &**manager,
        &SpaceSelector::id(&chat.id),
        UnsavedWork::default(),
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
    chat.id
}

#[tokio::test]
async fn a_removed_space_s_threads_lose_its_number_until_a_restore_and_follow_it() {
    let manager = Fixture::new().await;
    let chat = removed_chat(&manager).await;
    assert_eq!(thread_numbers(&manager, &chat).await, [None]);

    (manager
        .spaces
        .restore_space(&*manager, &SpaceSelector::id(&chat), None, Caller::root()))
    .await
    .unwrap();
    let number = space_number(&manager, &chat).await;
    assert_eq!(thread_numbers(&manager, &chat).await, [Some(number)]);
    let renumbered = chat.clone();
    (manager.store)
        .write(move |tx| {
            let to = shoal_ids::space_ids::SpaceNumber::new(number + 40);
            crate::spaces::records::renumber(tx, &renumbered, to)
        })
        .await
        .unwrap();
    assert_eq!(thread_numbers(&manager, &chat).await, [Some(number + 40)]);
}

#[tokio::test]
async fn forgetting_a_removal_record_deletes_the_threads_it_kept() {
    let manager = Fixture::new().await;
    let chat = removed_chat(&manager).await;
    let forgotten = chat.clone();
    (manager.store)
        .write(move |tx| super::forget(tx, &forgotten))
        .await
        .unwrap();
    assert!(thread_numbers(&manager, &chat).await.is_empty());
}

#[tokio::test]
async fn a_space_removed_without_a_removal_record_takes_its_threads() {
    let manager = Fixture::new().await;
    let chat = manager.chat("talk", "chat", None, None).await;
    manager.ask(&chat.id, "Which database?").await;
    let removed = chat.id.clone();
    (manager.store)
        .write(move |tx| crate::spaces::records::remove(tx, &removed))
        .await
        .unwrap();
    assert!(thread_numbers(&manager, &chat.id).await.is_empty());
}

#[test]
fn an_ordinary_removal_keeps_a_space_wait_failed_for_manual_resume() {
    let record = removed(
        "waiting",
        serde_json::json!({"launch": {
            "launch": {"agent": "codex", "prompt": null}, "blockers": [{"space": "dependency"}]
        }}),
    );
    let launch = super::for_removal(record).launch.unwrap();
    assert!(launch.failed.is_some(), "{launch:?}");
}

#[test]
fn completion_moves_with_the_claimed_record_and_clears_on_restore() -> anyhow::Result<()> {
    use crate::migrations::TESTED;
    use shoal_store::{
        removed_spaces::completed,
        test_support::{migrated_with, write_with},
    };

    let mut source = migrated_with(TESTED)?;
    let mut destination = migrated_with(TESTED)?;
    let from = write_with(&mut source, TESTED)?;
    let to = write_with(&mut destination, TESTED)?;
    let chat = removed(
        "chat",
        serde_json::json!({"repository_id": null, "completed": true}),
    );
    let id = &chat.space_id;
    super::record(&from, &chat);
    let package = super::find(&from.state(), id).unwrap();
    super::record(&to, &package);
    super::forget_moved(&from, id)?;
    assert!(!completed(&from.state(), id));
    assert!(completed(&to.state(), id));
    assert_eq!(super::take(&to, id).as_ref(), Some(&chat));
    assert!(!completed(&to.state(), id));
    Ok(())
}

#[tokio::test]
async fn a_rejected_import_discards_its_completion() {
    let manager = Fixture::new().await;
    let chat = removed(
        "chat",
        serde_json::json!({"repository_id": null, "completed": true}),
    );
    let id = chat.space_id.clone();
    manager
        .store
        .write(move |tx| {
            super::record(tx, &chat);
            Ok(())
        })
        .await
        .unwrap();
    manager.spaces.forget_unclaimed(&id).await;
    assert!(!shoal_store::removed_spaces::completed(
        &manager.store.state(),
        &id
    ));
    assert!(!shoal_store::removed_spaces::is_removed(
        &manager.store.state(),
        &id
    ));
}

#[test]
fn a_removal_record_lasts_as_long_as_the_checkpoints_of_the_worktrees_it_held() {
    let checkpoint = |expires_at: i64| {
        serde_json::json!({"worktree_id": "held", "repository_id": "repo", "number": 1,
            "expires_at": expires_at, "cause": "removal", "branch": "held",
            "head": "a".repeat(40), "commit": "b".repeat(40), "files_omitted": false,
            "created_at": 1})
    };
    let removed: crate::model::RemovedSpace = serde_json::from_value(serde_json::json!({
        "workspace_id": "holder", "repository_id": null, "name": "holder",
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "parent": shoal_protocol::model::SpaceRef::root(),
        "cause": "manual", "removed_at": 0, "expires_at": 10,
        "held_worktrees": [
            {"checkpoint": checkpoint(50), "branch": "held", "access": "write"},
            {"checkpoint": checkpoint(30), "branch": "other", "access": "read"},
        ],
    }))
    .unwrap();

    let kept = super::keeping_held(removed);

    assert_eq!(kept.expires_at.seconds(), 50);
}
