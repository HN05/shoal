use super::{Ending, Updates, ending};
use crate::wait::UpdatesExt;

#[test]
fn only_a_wait_that_ends_without_updates_is_logged() {
    let delivered = Updates::messages(Vec::new());
    assert_eq!(ending(&Ok(delivered)), None);
    assert_eq!(ending(&Ok(Updates::superseded())), Some(Ending::Superseded));
    let failed = ending(&Err(anyhow::anyhow!("scope_denied")));
    assert_eq!(failed, Some(Ending::Failed("scope_denied".into())));
}

#[tokio::test]
async fn a_failed_wake_leaves_its_error_in_the_chat_log() {
    use super::{SpaceEvent, SpaceSelector, WakeEnd};
    use crate::stand_in::fixture::Fixture;

    let mut fixture = Fixture::new("").await;
    let chat = fixture.chat("plan", None, "coordinate").await;
    let failure = WakeEnd::Failed {
        error: "cannot submit prompt".into(),
    };
    fixture
        .links
        .report_wake_end(&fixture.daemon, &SpaceSelector::id(&chat.id), &failure)
        .await
        .unwrap();
    let events = fixture.events(&chat.id).await;
    let last = events.last().unwrap();
    assert!(matches!(last.event, SpaceEvent::WakeFailed), "{last:?}");
    assert_eq!(last.error.as_deref(), Some("cannot submit prompt"));
}
