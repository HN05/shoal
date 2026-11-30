use shoal_schedule::placement::snapshot::Lifetime;

use crate::model::{EventCause, Space};
use crate::stand_in::Fixture;

/// The lifetime the hub places `space` by when it hands the space over.
async fn handover_lifetime(manager: &Fixture, space: &Space) -> Lifetime {
    let spaces = &manager.spaces;
    let mut packaged =
        (spaces.present_removal_record(&**manager, &space.id, None, EventCause::Manual))
            .await
            .unwrap();
    let session = serde_json::json!({"execution": "e1", "agent": "claude", "mode": "chat"});
    packaged.last_sessions = vec![serde_json::from_value(session).unwrap()];
    let start = spaces.package_start(&**manager, space, &packaged).await;
    start.unwrap().lifetime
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
