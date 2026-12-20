//! Which waiting preparations a change checks.
use std::collections::HashSet;

use shoal_agents::daemon::Preparations;
use shoal_store::Key;
use shoal_store::kinds::Kind;
use shoal_store::space_records::SpaceKind;
use shoal_store::watches::Watch;

use super::*;

/// The watch the dispatcher keeps of what waiting preparations read.
fn watch(manager: &Arc<Manager>) -> Watch {
    let mut interests = Vec::from(shoal_agents::queue::blockers::dependents::interests());
    interests.extend(Preparations::interests(&**manager));
    manager.store.watch_records(interests)
}

fn only(workspaces: &[&Workspace]) -> Changes {
    let keys: HashSet<_> = (workspaces.iter())
        .map(|workspace| (SpaceKind::NAME, Key::new(workspace.id.as_str())))
        .collect();
    Changes::Keys(keys)
}

#[tokio::test]
async fn a_blocker_s_completion_checks_only_the_preparation_that_waits_for_it() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let api = create(&manager, &repo, "api").await;
    let docs = create(&manager, &repo, "docs").await;
    let ui = *start(
        &manager,
        &repo,
        "ui",
        vec![Blocker::Space(api.id.to_string())],
    )
    .await
    .workspace;
    let site = *start(
        &manager,
        &repo,
        "site",
        vec![Blocker::Space(docs.id.to_string())],
    )
    .await
    .workspace;
    let mut watch = watch(&manager);

    done(&manager, &api).await;
    let changes = watch.drain().expect("the completion reaches ui");
    assert_eq!(changes, only(&[&ui]));
    manager
        .spaces
        .start_waiting_preparations(&manager.daemon(), &changes)
        .await
        .unwrap();

    assert!(manager.operations.runs_in(&ui.id));
    assert!(!manager.operations.runs_in(&site.id));
}

#[tokio::test]
async fn a_base_space_s_new_worktree_checks_the_preparation_built_on_it() {
    let (temp, manager) = manager().await;
    let repo = register(&manager, &temp, "repo").await;
    let (api, ui, gate) = waiting_on_a_pending_base(&manager, &repo).await;
    let mut watch = watch(&manager);
    let daemon = manager.daemon();

    done(&manager, &gate).await;
    let changes = watch.drain().expect("the completion reaches api");
    assert_eq!(changes, only(&[&api]));
    (manager.spaces)
        .start_waiting_preparations(&daemon, &changes)
        .await
        .unwrap();
    watch.drain();
    (manager.spaces)
        .create_pending_worktree(&*manager, &SpaceSelector::id(&api.id))
        .await
        .unwrap();
    let changes = watch.drain().expect("api's worktree reaches ui");
    (manager.spaces)
        .start_waiting_preparations(&daemon, &changes)
        .await
        .unwrap();

    assert_eq!(changes, only(&[&ui]));
    assert!(manager.operations.runs_in(&ui.id));
}
