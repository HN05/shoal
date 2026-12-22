use super::*;
use crate::test_support::{agent_on, repo_on, routed};

#[tokio::test]
async fn a_forge_that_cannot_mark_merged_sends_nothing() {
    let server = routed(Vec::new());
    let repo = repo_on(&server, ForgeKind::GitHub, "team/app");
    let account = agent_on(&server, "token");
    let commit = CommitId::from("0123456789abcdef0123456789abcdef01234567");
    let marked = repo
        .mark_merged(&account, PullNumber::new(7), &commit)
        .await;
    let error = marked.unwrap_err();
    let unsupported = error.downcast_ref::<shoal_forge_types::capability::Unsupported>();
    assert_eq!(
        unsupported.map(|refusal| refusal.capability),
        Some(Capability::MarkMerged),
        "{error:#}"
    );
    assert!(server.received().is_empty());
}
