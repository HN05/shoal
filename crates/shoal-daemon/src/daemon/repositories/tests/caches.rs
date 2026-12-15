use crate::caches::Layout;
use crate::daemon::scope::Caller;
use crate::{
    config::repo::{Cache, CacheScope},
    daemon::{
        executions::ExecutionKind,
        test_support::{manager, repository},
    },
};
use shoal_protocol::cleanup::Emptying;
use std::collections::BTreeMap;

#[tokio::test]
async fn caches_empty_only_while_nothing_uses_them() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        None
    );

    let configured = BTreeMap::from([(
        "go".to_owned(),
        Cache {
            scope: CacheScope::Shared,
        },
    )]);
    let go = crate::caches::directories(&repo, &configured).unwrap()["go"].clone();
    std::fs::write(go.join("entry"), "cached").unwrap();
    let emptied = Emptying::Emptied {
        caches: vec!["go".into()],
    };
    let busy = Emptying::Busy {
        caches: vec!["go".into()],
    };

    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        Some(busy.clone())
    );
    manager
        .agents
        .finish_execution(
            &*manager,
            execution.plan.id,
            ExecutionKind::Command,
            Some(0),
        )
        .await
        .unwrap();

    let seed = manager.repositories.pause_idle_seed(&repo.id).unwrap();
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        Some(busy)
    );
    drop(seed);

    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, true)
            .await
            .unwrap(),
        Some(emptied.clone())
    );
    assert!(go.join("entry").exists());
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        Some(emptied)
    );
    assert!(!go.exists());
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        None
    );

    // A pass interrupted before purging leaves nothing behind for long.
    let layout = Layout::of(&repo);
    crate::caches::directories(&repo, &configured).unwrap();
    layout.move_aside(&layout.plan().unwrap().unwrap()).unwrap();
    let trash = layout.root().join("trash");
    assert!(trash.is_dir());
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        None
    );
    assert!(!trash.exists());
}

#[tokio::test]
async fn executions_do_not_start_without_their_caches() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        "[caches.go]\nscope = 'shared'\n",
    )
    .unwrap();
    let caches = Layout::of(&repo).root().to_owned();
    std::fs::create_dir_all(&caches).unwrap();
    std::fs::write(caches.join("owner"), "someone else\n").unwrap();
    let refused = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await;
    assert!(
        refused.is_err(),
        "an unmarked cache directory refuses the execution"
    );
    // No execution stayed recorded: once the directory is the
    // repository's, the caches are not busy.
    std::fs::write(caches.join("owner"), format!("{}\n", repo.id)).unwrap();
    let configured = BTreeMap::from([(
        "go".to_owned(),
        Cache {
            scope: CacheScope::Shared,
        },
    )]);
    crate::caches::directories(&repo, &configured).unwrap();
    assert_eq!(
        manager
            .repositories
            .empty_caches(&repo, false)
            .await
            .unwrap(),
        Some(Emptying::Emptied {
            caches: vec!["go".into()]
        })
    );
}

#[tokio::test]
async fn hooks_the_cli_runs_find_their_caches_prepared() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "agent".into(), None, None, None)
        .await
        .unwrap();
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        "hooks.post_setup = 'attach.sh'\n[caches.go]\nscope = 'shared'\n",
    )
    .unwrap();
    manager
        .spaces
        .workspace_hook(&*manager, &workspace, crate::hooks::HookKind::PostSetup)
        .await
        .unwrap()
        .unwrap();
    let configured = BTreeMap::from([(
        "go".to_owned(),
        Cache {
            scope: CacheScope::Shared,
        },
    )]);
    let go = Layout::of(&repo).locate(&configured)["go"].clone();
    assert!(go.is_dir());
    assert_eq!(
        crate::caches::directories(&repo, &configured).unwrap()["go"],
        go
    );
}
