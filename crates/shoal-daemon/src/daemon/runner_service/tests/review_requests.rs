//! A continuing trigger's review requests of the reviewers it started.
use std::sync::Arc;

use shoal_protocol::config::modes::ModeName;
use shoal_protocol::launches::{Launch, LaunchSource};
use shoal_protocol::reviews::{InfluenceKind, Review};
use shoal_protocol::space_names::SpaceSelector;
use shoal_runner::daemon::ReviewRequests;

use crate::daemon::{
    Manager,
    scope::Caller,
    test_support::{caller_in, configure, manager, repository},
};
use crate::model::Workspace;

/// Commit an empty change named `name` in `workspace`; its new HEAD.
fn commit(workspace: &Workspace, name: &str) -> String {
    let path = &workspace.path;
    shoal_core::test_support::git(path, &["commit", "--allow-empty", "-qm", name]);
    shoal_core::test_support::git(path, &["rev-parse", "HEAD"])
        .trim()
        .to_owned()
}

/// The latest review of `workspace`'s work, once cancelled, so the next
/// request may move its reviewer.
async fn cancel_latest(manager: &Arc<Manager>, workspace: &Workspace) -> Review {
    let selector = SpaceSelector::id(&workspace.id);
    let latest = manager.reviews.latest(&**manager, &selector).await.unwrap();
    (manager.reviews)
        .cancel(manager.as_ref(), None, Some(latest.id), None)
        .await
        .unwrap();
    latest
}

#[tokio::test]
async fn a_continued_request_moves_its_reviewer_and_a_steered_one_gives_way() {
    let (root, manager) = manager().await;
    configure(&manager, "[agents.profiles.fake]\ncommand = ['true']\n").await;
    let path = repository(root.path(), "repo");
    let repo = (manager.repositories)
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "fix-login".into(), None, None, None)
        .await
        .unwrap();
    commit(&workspace, "one");
    let launch = Launch {
        agent: Some("fake".into()),
        mode: Some(ModeName::REVIEW),
        parent: Some(SpaceSelector::id(&workspace.id)),
        ..Launch::default()
    };
    let daemon = manager.daemon();
    let launched = (manager.spaces).launch(
        &daemon,
        launch.clone(),
        LaunchSource::Manual,
        Caller::root(),
    );
    launched.await.unwrap();
    let first = cancel_latest(&manager, &workspace).await;
    let reviewer = first.reviewer().unwrap().id.clone();

    let head = commit(&workspace, "two");
    let continued = ReviewRequests::request_review(manager.clone(), launch.clone());
    assert_eq!(continued.await.unwrap(), reviewer);
    let moved = cancel_latest(&manager, &workspace).await;
    assert_eq!(
        moved.head.as_ref().map(|head| head.as_str()),
        Some(head.as_str())
    );

    let steering = caller_in(&SpaceSelector::id(&workspace.id));
    (manager.reviews)
        .record_influence_on(&steering, &reviewer, InfluenceKind::Message)
        .await
        .unwrap();
    commit(&workspace, "three");
    let replaced = ReviewRequests::request_review(manager.clone(), launch);
    assert_ne!(replaced.await.unwrap(), reviewer);
}
