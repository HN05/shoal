use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::time::UnixTime;
use std::path::PathBuf;

/// A chat whose ACP agent wrote the session file it returns.
async fn chat_with_session_file(manager: &Fixture) -> (SpaceId, PathBuf) {
    let chat = manager.chat("talk", "chat", None, None).await;
    let sessions = manager.paths.acp_sessions(&chat.id);
    std::fs::create_dir_all(&sessions).unwrap();
    let file = sessions.join("ses_1.jsonl");
    std::fs::write(&file, "{}\n").unwrap();
    (chat.id, file)
}

async fn remove(manager: &Fixture, id: &SpaceId) {
    (manager.spaces.remove_selected(
        &**manager,
        &SpaceSelector::id(id),
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_removed_space_keeps_its_acp_session_files_through_its_restore() {
    let manager = Fixture::new().await;
    let (id, file) = chat_with_session_file(&manager).await;

    remove(&manager, &id).await;
    manager.spaces.expire_acp_sessions().await.unwrap();
    assert!(file.exists());
    (manager.spaces)
        .restore_space(&*manager, &SpaceSelector::id(&id), None, Caller::root())
        .await
        .unwrap();
    manager.spaces.expire_acp_sessions().await.unwrap();

    assert_eq!(std::fs::read_to_string(&file).unwrap(), "{}\n");
}

#[tokio::test]
async fn acp_session_files_go_once_the_removal_record_expires() {
    let manager = Fixture::new().await;
    let (id, file) = chat_with_session_file(&manager).await;
    remove(&manager, &id).await;
    let expired = id.clone();
    (manager.store)
        .write(move |db| {
            shoal_store::test_support::seeds::expire_removal_record(
                db,
                &expired,
                UnixTime::from_seconds(0),
            );
            Ok(())
        })
        .await
        .unwrap();

    manager.spaces.expire_checkpoints(&*manager).await.unwrap();
    manager.spaces.expire_acp_sessions().await.unwrap();

    assert!(!file.exists());
    assert!(!manager.paths.acp_sessions(&id).exists());
}

#[tokio::test]
async fn acp_session_files_of_a_space_without_any_record_go_and_a_live_spaces_stay() {
    let manager = Fixture::new().await;
    let (_, live) = chat_with_session_file(&manager).await;
    let unowned = manager.paths.acp_sessions(&SpaceId::from("gone"));
    std::fs::create_dir_all(&unowned).unwrap();

    manager.spaces.expire_acp_sessions().await.unwrap();

    assert!(!unowned.exists());
    assert!(live.exists());
}
