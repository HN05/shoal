use super::*;
use crate::test_support::{agent_on, repo_on, routed};
use shoal_forge_types::capability::Unsupported;

#[tokio::test]
async fn a_forge_without_label_events_sends_nothing() {
    let server = routed(Vec::new());
    let repo = repo_on(&server, ForgeKind::Bitbucket, "team/app");
    let account = agent_on(&server, "token");
    let read = repo
        .label_addition(&account, PullNumber::new(7), "queue")
        .await;
    let error = read.unwrap_err();
    let unsupported = error.downcast_ref::<Unsupported>();
    assert_eq!(
        unsupported.map(|refusal| refusal.capability),
        Some(Capability::LabelEvents),
        "{error:#}"
    );
    assert!(server.received().is_empty());
}
