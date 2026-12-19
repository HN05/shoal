use shoal_daemon_base::callers::Caller;

use crate::revert::{operation, tests::forge_revert};
use crate::stand_in::fixture::Fixture;
use shoal_store::test_support::refusals::{Changes, Refusal};

#[tokio::test]
async fn a_failed_revert_assignment_starts_no_worker_and_forgets_the_revert() {
    let mut fixture = Fixture::new("").await;
    let workspace = fixture.workspace("work", "topic").await;
    let links = &fixture.links;
    links.operations.fake_workers();
    Refusal::of(&["link_operations"], "worker assignment failed")
        .only(Changes::Replacements)
        .impose_in(&fixture.store)
        .await
        .unwrap();
    let error = links
        .record_revert(
            std::sync::Arc::new(fixture.daemon),
            workspace.repository_id(),
            forge_revert(),
            (None, Caller::root()),
        )
        .await
        .unwrap_err();
    assert!(
        format!("{error:#}").contains("worker assignment failed"),
        "{error:#}"
    );
    assert!(!links.operations.runs_in(&workspace.id));
    assert!(operation::all(&fixture.store.state()).unwrap().is_empty());
}
