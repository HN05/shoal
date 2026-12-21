use shoal_protocol::placement::snapshot::{Fit, Lifetime, Request};

use crate::model::{EventCause, Space};
use crate::stand_in::Fixture;

async fn handover_start(manager: &Fixture, space: &Space) -> Request {
    let spaces = &manager.spaces;
    let mut packaged =
        (spaces.present_removal_record(&**manager, &space.id, None, EventCause::Manual))
            .await
            .unwrap();
    let session = serde_json::json!({"execution": "e1", "agent": "claude", "mode": "chat"});
    packaged.last_sessions = vec![serde_json::from_value(session).unwrap()];
    let start = spaces.package_start(&**manager, space, &packaged).await;
    start.unwrap()
}

async fn handover_lifetime(manager: &Fixture, space: &Space) -> Lifetime {
    handover_start(manager, space).await.lifetime
}

#[tokio::test]
async fn a_disposable_chat_hands_over_as_disposable_work() {
    let manager = Fixture::new().await;
    let lasting = manager.chat("lead", "chat", None, None).await;
    let scratch = manager.disposable_chat("scratch", None, None).await;

    assert_eq!(
        handover_lifetime(&manager, &lasting).await,
        Lifetime::Lasting
    );
    assert_eq!(
        handover_lifetime(&manager, &scratch).await,
        Lifetime::Disposable
    );
}

#[tokio::test]
async fn a_chat_in_a_repository_hands_over_needing_a_mode_in_one_of_any_kind() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let started = manager.chat("started", "worker", Some(&repo), None).await;
    let start = handover_start(&manager, &started).await;
    let fit = start.agent.map(|start| start.fit);
    let in_repository = Fit {
        worktree: None,
        branch: None,
        repository: Some(true),
    };
    assert_eq!(fit, Some(in_repository));
}

#[tokio::test]
async fn a_space_with_a_carried_launch_hands_over_needing_its_agent() {
    let manager = Fixture::new().await;
    let chat = manager.chat("lead", "chat", None, None).await;
    let spaces = &manager.spaces;
    let mut packaged =
        (spaces.present_removal_record(&*manager, &chat.id, None, EventCause::Manual))
            .await
            .unwrap();
    let launch = serde_json::json!({"launch": {"agent": "codex", "prompt": "Fix it"}});
    packaged.launch = Some(serde_json::from_value(launch).unwrap());
    let session = serde_json::json!({"execution": "e1", "agent": "claude", "mode": "chat"});
    packaged.last_sessions = vec![serde_json::from_value(session).unwrap()];
    let start = spaces.package_start(&*manager, &chat, &packaged).await;
    let agent = start.unwrap().agent.and_then(|start| start.agent);
    assert_eq!(agent.as_deref(), Some("codex"));
}

#[tokio::test]
async fn a_space_with_a_carried_launch_hands_over_in_the_launch_s_mode() {
    let manager = Fixture::new().await;
    let chat = manager.chat("lead", "chat", None, None).await;
    let spaces = &manager.spaces;
    let mut packaged =
        (spaces.present_removal_record(&*manager, &chat.id, None, EventCause::Manual))
            .await
            .unwrap();
    let launch = serde_json::json!({"launch": {"agent": "claude", "prompt": "Plan it",
        "mode": "orchestrate"}});
    packaged.launch = Some(serde_json::from_value(launch).unwrap());
    let start = spaces.package_start(&*manager, &chat, &packaged).await;
    let mode = start.unwrap().agent.and_then(|start| start.mode);
    assert_eq!(mode.as_deref(), Some("orchestrate"));
}
