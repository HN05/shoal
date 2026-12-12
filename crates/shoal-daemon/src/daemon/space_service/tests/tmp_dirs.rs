use crate::daemon::scope::Caller;
use shoal_ids::space_ids::SpaceId;
use std::os::unix::fs::PermissionsExt;

use crate::{
    daemon::{
        executions::ExecutionKind,
        test_support::{manager, repository},
    },
    env,
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_protocol::space_names::SpaceSelector;

#[tokio::test]
async fn a_workspace_has_its_own_tmpdir_until_it_is_removed() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await
        .unwrap();
    let expected = repo.workspaces_dir.join(".tmp").join(&workspace.id);

    let exported = manager
        .spaces
        .space_environment(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(exported[env::TMPDIR], expected.to_str().unwrap());
    let mode = std::fs::metadata(&expected).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o700);
    std::fs::remove_dir(&expected).unwrap();
    let started = manager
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
    assert_eq!(started.plan.environment[env::TMPDIR], expected.as_os_str());
    assert!(expected.is_dir(), "a tracked execution creates it");
    let settings = manager
        .repositories
        .workspace_settings(&*manager, &workspace)
        .await
        .unwrap();
    let hooks = (manager.spaces.hook_environment(
        &*manager,
        &workspace,
        Some(workspace.repository_id()),
        &settings,
    ))
    .await
    .unwrap();
    assert_eq!(hooks[env::TMPDIR], expected.as_os_str());
    let removed = manager
        .spaces
        .removed_workspace_environment(&*manager, &workspace)
        .await
        .unwrap();
    assert!(
        !removed.contains_key(env::TMPDIR),
        "post-remove inherits it"
    );
    manager
        .agents
        .finish_execution(&*manager, started.plan.id, ExecutionKind::Command, Some(0))
        .await
        .unwrap();

    std::fs::write(expected.join("scratch"), "garbage").unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!expected.exists());
}

#[tokio::test]
async fn the_sweep_deletes_temporary_directories_without_a_record() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await
        .unwrap();
    let chat = manager
        .start_chat(repo.id.clone().into(), "talk".into(), "claude".into(), None)
        .await
        .unwrap();
    let layout = crate::tmp_dirs::Layout::of(&repo);
    let kept = layout.prepare(&workspace.id).unwrap();
    let orphan = layout
        .prepare(&SpaceId::from("removed-workspace-id"))
        .unwrap();
    std::fs::write(orphan.join("scratch"), "garbage").unwrap();

    manager.spaces.sweep_tmp_dirs(&*manager).await.unwrap();
    assert!(!orphan.exists());
    assert!(kept.is_dir());
    assert!(chat.tmp_dir.unwrap().is_dir());
}

#[tokio::test]
async fn a_workspace_s_directories_are_its_worktree_git_directory_caches_and_tmpdir() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await
        .unwrap();
    std::fs::write(
        workspace.path.join(".shoal.toml"),
        "[caches.go]\nscope = 'shared'\n",
    )
    .unwrap();
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    let go = shoal_core::config::repo::Cache {
        scope: shoal_core::config::repo::CacheScope::Shared,
    };
    let configured = std::collections::BTreeMap::from([("go".to_owned(), go)]);
    let cache = shoal_core::caches::locate(&repo, &configured)["go"].clone();

    let directories = manager
        .spaces
        .workspace_directories(&*manager, &workspace.id)
        .await
        .unwrap();
    let tmp_dir = repo.workspaces_dir.join(".tmp").join(&workspace.id);
    let git = shoal_git::common_dir(&checkout).await.unwrap();
    assert_eq!(directories, [workspace.path.clone(), git, cache, tmp_dir]);
}
