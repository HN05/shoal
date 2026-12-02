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
    // a new one, which its checkpoints moved to.
    let removed = manager.spaces.removed_spaces().await.unwrap();
    let ids = |kind: fn(&RemovedSpace) -> bool| -> Vec<SpaceId> {
        (removed.iter().filter(|removed| kind(removed)))
            .map(|removed| removed.space_id.clone())
            .collect()
    };
    assert_eq!(
        ids(|removed| removed.chat().is_some()),
        std::slice::from_ref(&workspace.id)
    );
    let workspaces = ids(|removed| removed.workspace().is_some());
    let [record] = workspaces.as_slice() else {
        panic!("{removed:?}");
    };
    let record = record.clone();
    let owner = record.clone();
    let checkpoints: i64 = (manager.store)
        .read(move |db| {
            Ok(db.query_row(
                "SELECT COUNT(*) FROM checkpoints WHERE workspace_id=?1",
                [&owner],
                |row| row.get(0),
            )?)
        })
        .await
        .unwrap();
    assert_eq!(checkpoints, 1);

    let restored = manager
        .spaces
        .restore_space(&*manager, &chat, Caller::root())
        .await
        .unwrap();
    assert!(matches!(restored, crate::model::RestoredSpace::Chat(_)));
    // The workspace restores beside the chat, under its record's ID.
    let restored =
        (manager
            .spaces
            .restore_space(&*manager, &SpaceSelector::id(&record), Caller::root()))
        .await
        .unwrap();
    let crate::model::RestoredSpace::Workspace(restored) = restored else {
        panic!("{restored:?}");
    };
    assert_eq!(restored.opened.workspace.id, record);
    assert!(manager.spaces.removed_spaces().await.unwrap().is_empty());
}

/// A record of `kind`'s fields, removed by hand and kept long.
fn removed(id: &str, kind: serde_json::Value) -> RemovedSpace {
    let mut record = serde_json::json!({
        "workspace_id": id, "repository_id": "repo", "name": id,
        "links": {"issues": [], "prs": [], "opened": [], "related": []},
        "cause": "manual", "removed_at": 1, "expires_at": 4_000_000_000_i64,
    });
    record
        .as_object_mut()
        .unwrap()
        .extend(kind.as_object().unwrap().clone());
    serde_json::from_value(record).unwrap()
}

#[test]
fn removal_records_round_trip_through_their_columns_and_json() -> anyhow::Result<()> {
    let mut db = shoal_store::test_support::migrated_with(crate::migrations::TESTED)?;
    let db = &shoal_store::test_support::write(&mut db).unwrap();
    let repository = shoal_protocol::test_support::repository("repo", std::path::Path::new("/r"));
    shoal_store::test_support::seeds::repository(db, &repository)?;
    let checkpoint = serde_json::json!({
        "workspace_id": "work", "repository_id": "repo", "number": 2, "cause": "removal",
        "branch": "fix", "head": "a".repeat(40), "commit": "a".repeat(40),
        "files_omitted": false, "created_at": 1, "expires_at": 4_000_000_000_i64,
    });
    let workspace = removed(
        "work",
        serde_json::json!({"checkpoint": checkpoint, "branch": "fix"}),
    );
    let chat = removed(
        "chat",
        serde_json::json!({"chat": {"mode": "chat", "workspace": {
            "id": "work", "name": "fix", "branch": "fix"}}}),
    );
    for record in [&workspace, &chat] {
        super::record(db, record)?;
        assert_eq!(super::find(db, &record.space_id)?.as_ref(), Some(record));
    }
    let mut records = db.prepare("SELECT record FROM removed_spaces ORDER BY space_id")?;
    let records = records
        .query_map([], |row| row.get::<_, String>(0))?
        .map(|record| Ok(serde_json::from_str(&record?)?))
        .collect::<anyhow::Result<Vec<serde_json::Value>>>()?;
    let [chat, workspace] = records.as_slice() else {
        panic!("{records:?}");
    };
    for moved in ["workspace_id", "repository_id", "expires_at"] {
        assert!(workspace.get(moved).is_none(), "{workspace}");
    }
    assert_eq!(workspace["name"], "work", "{workspace}");
    assert_eq!(chat["chat"]["workspace"]["id"], "work", "{chat}");
    Ok(())
}

#[test]
fn a_rekeyed_workspace_s_chats_name_its_new_id() {
    let ran_in = |id: &str| {
        removed(
            &format!("chat-{id}"),
            serde_json::json!({"chat": {"mode": "chat", "workspace": {
                "id": id, "name": "fix", "branch": "fix"}}}),
        )
    };
    let elsewhere = removed("chat", serde_json::json!({"chat": {"mode": "chat"}}));
    let moved = super::moved_with(
        vec![ran_in("work"), ran_in("other"), elsewhere],
        &SpaceId::from("work"),
        &SpaceId::from("own"),
    );
    let moved: Vec<_> = (moved.iter())
        .map(|chat| {
            (
                chat.space_id.as_str(),
                chat.chat().and_then(|kept| kept.workspace.clone()),
            )
        })
        .map(|(id, workspace)| (id, workspace.map(|workspace| workspace.id.to_string())))
        .collect();
    assert_eq!(moved, [("chat-work", Some("own".to_owned()))]);
}

/// The number each thread of the space `id` is numbered in, `None` for an
/// unnumbered one, by the thread's ID.
async fn thread_numbers(manager: &Fixture, id: &SpaceId) -> Vec<Option<u32>> {
    let id = id.clone();
    (manager.store)
        .read(move |db| {
            Ok(db
                .prepare(
                    "SELECT n.space_number FROM threads n JOIN thread_states t ON t.id=n.id
                        WHERE t.space_id=?1 ORDER BY n.id",
                )?
                .query_map([&id], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?)
        })
        .await
        .unwrap()
}

/// The number the space `id` has now.
async fn space_number(manager: &Fixture, id: &SpaceId) -> u32 {
    let id = id.clone();
    (manager.store)
        .read(move |db| {
            Ok(
                db.query_row("SELECT number FROM spaces WHERE id=?1", [&id], |row| {
                    row.get(0)
                })?,
            )
        })
        .await
        .unwrap()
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
        .restore_space(&*manager, &SpaceSelector::id(&chat), Caller::root()))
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
