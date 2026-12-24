use crate::daemon::Manager;
use crate::model::EventCause;
use crate::model::Space;
use crate::model::Workspace;
use shoal_core::test_support::stalls::guard;

use crate::daemon::{
    links::pr::Action,
    test_support::{manager, repository},
    workspace_files::Attacher,
};
use shoal_protocol::assignments::Done;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::Arc;

async fn fixture() -> (tempfile::TempDir, Arc<Manager>, Workspace) {
    let (root, manager) = manager().await;
    let path = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "finished".into(), None, None, None)
        .await
        .unwrap();
    (root, manager, workspace)
}

#[tokio::test]
async fn completion_without_cleanup_blocks_idle_and_pr_cleanup_until_requested() {
    let (_root, manager, workspace) = guard("the fixture", fixture()).await;
    guard(
        "the config's write",
        manager.write_local_config(
            workspace.repository_id(),
            Some("[cleanup.done]\nenabled = false\n".into()),
        ),
    )
    .await
    .unwrap();
    guard(
        "the PR's link",
        manager.links.set_pr(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Action::Acknowledge,
        ),
    )
    .await
    .unwrap();
    guard(
        "the done mark",
        manager.spaces.mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        ),
    )
    .await
    .unwrap();
    let reopened = guard(
        "the reopened manager",
        crate::daemon::test_support::reopen(&manager),
    )
    .await;
    drop(manager);
    assert!(
        guard(
            "the cleanup snapshot",
            reopened.spaces.cleanup_snapshot(&*reopened, &workspace.id)
        )
        .await
        .unwrap()
        .is_none()
    );
    guard(
        "the completed spaces' sweep",
        reopened.spaces.sweep_completed(&*reopened),
    )
    .await
    .unwrap();
    guard("the PR sweep", reopened.sweep_prs()).await.unwrap();
    assert!(workspace.path.exists());
    guard(
        "the done mark",
        reopened.spaces.mark_space_done(
            &*reopened,
            &SpaceSelector::id(&workspace.id),
            Done {
                cleanup: true,
                ..Done::default()
            },
            &Attacher::User,
        ),
    )
    .await
    .unwrap();
    guard("the PR sweep", reopened.sweep_prs()).await.unwrap();
    assert!(!workspace.path.exists());
    assert!(
        guard("the completion", reopened.spaces.completion(&workspace.id))
            .await
            .unwrap()
            .is_none()
    );
    guard("the store's shutdown", reopened.store.shutdown()).await;
}

#[tokio::test]
async fn undone_withdraws_completion_without_blocking_cleanup() {
    let (_root, manager, workspace) = fixture().await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                cleanup: true,
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    let withdrawn = manager
        .spaces
        .undo_space_done(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(withdrawn.cleanup);
    manager
        .spaces
        .undo_space_done(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap_err();
    assert!(
        manager
            .spaces
            .completion(&workspace.id)
            .await
            .unwrap()
            .is_none()
    );
    // Without completion, links or holds the workspace is an idle candidate again.
    assert!(
        manager
            .spaces
            .cleanup_snapshot(&*manager, &workspace.id)
            .await
            .unwrap()
            .is_some()
    );
    // A hold, not the withdrawn completion, keeps a merged workspace.
    manager
        .spaces
        .acquire_hold(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            "review".into(),
            None,
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    manager
        .links
        .set_pr(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Action::Acknowledge,
        )
        .await
        .unwrap();
    manager.sweep_prs().await.unwrap();
    assert!(workspace.path.exists());
    manager
        .spaces
        .release_hold(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            "review".into(),
            crate::model::HoldPlacer::User,
        )
        .await
        .unwrap();
    manager.sweep_prs().await.unwrap();
    assert!(!workspace.path.exists());
}

#[tokio::test]
async fn issue_and_watch_completion_wait_for_explicit_done() {
    let (_root, manager, workspace) = fixture().await;
    let id = workspace.id.clone();
    let record = serde_json::json!({
        "urls": ["https://github.com/team/repo/pull/1"],
        "head": null,
        "error": null,
    })
    .to_string();
    manager
        .store
        .write(move |db| {
            // Without an origin, any issue or PR lookup would record an error.
            shoal_links::pr::record::put_json(db, &id, serde_json::from_str(&record)?)?;
            shoal_links::issue::details::link(db, &id, "https://github.com/team/repo/issues/1");
            Ok(())
        })
        .await
        .unwrap();
    manager.sweep_prs().await.unwrap();
    let inspection = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(inspection.completion.is_none());
    assert!(inspection.issues[0].error.is_none());
    assert!(inspection.pr_cleanup.unwrap().error.is_none());
    // Explicit completion applies the watch's merge checks.
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                cleanup: true,
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    manager.sweep_prs().await.unwrap();
    let inspection = manager
        .spaces
        .inspect_workspace(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert!(inspection.pr_cleanup.unwrap().error.is_some());
    assert!(workspace.path.exists());
}

#[tokio::test]
async fn threads_asked_after_done_retain_completion_and_pr_cleanup() {
    let (_root, manager, workspace) = fixture().await;
    // Done closes the threads opened before it.
    crate::daemon::test_support::ask(&manager, &workspace.id, "Anything else?").await;
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done::default(),
            &Attacher::User,
        )
        .await
        .unwrap();
    let question =
        crate::daemon::test_support::ask(&manager, &workspace.id, "Anything more?").await;
    manager.spaces.sweep_completed(&*manager).await.unwrap();
    assert!(workspace.path.exists());
    manager
        .links
        .set_pr(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Action::Acknowledge,
        )
        .await
        .unwrap();
    manager.sweep_prs().await.unwrap();
    assert!(workspace.path.exists());
    let completion = manager
        .spaces
        .completion(&workspace.id)
        .await
        .unwrap()
        .unwrap();
    assert!(completion.error.is_none());
    // A thread opened after a sweep checked for one still stops its removal.
    manager
        .spaces
        .remove_completed(
            &*manager,
            &Space::from(workspace.clone()),
            &completion,
            EventCause::Completion,
        )
        .await
        .unwrap_err();
    manager
        .spaces
        .remove_merged(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            &completion.head,
        )
        .await
        .unwrap_err();
    assert!(workspace.path.exists());
    assert_eq!(
        manager
            .coordination
            .waiting_here(&workspace.id)
            .await
            .unwrap(),
        1
    );
    crate::daemon::test_support::answer(&manager, question.number, "No").await;
    manager.sweep_prs().await.unwrap();
    assert!(!workspace.path.exists());
}
