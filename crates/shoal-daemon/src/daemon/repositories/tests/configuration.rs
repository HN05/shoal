//! The configuration layers of the workspaces and chats of a repository.
use crate::daemon::scope::Caller;
use crate::daemon::test_support;
use shoal_protocol::space_names::SpaceSelector;

/// A registered repository and its local config's directory, which does not
/// exist yet.
async fn repository_with_local_directory() -> (
    tempfile::TempDir,
    std::sync::Arc<crate::daemon::Manager>,
    crate::model::Repository,
    std::path::PathBuf,
) {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let local = manager
        .repositories
        .local_config_path(&repo.id)
        .await
        .unwrap();
    let directory = local.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir(&directory);
    (root, manager, repo, directory)
}

#[tokio::test]
async fn a_workspace_recorded_where_the_local_config_belongs_is_never_local_config() {
    let (_root, manager, repo, directory) = repository_with_local_directory().await;
    let workspace = manager
        .create_workspace(&repo.id, "worker".into(), None, None, None)
        .await
        .unwrap();
    // An earlier version accepted this explicit workspace path.
    test_support::git(
        &repo.path,
        &[
            "worktree",
            "move",
            workspace.path.to_str().unwrap(),
            directory.to_str().unwrap(),
        ],
    );
    let (id, path) = (workspace.id.clone(), directory.clone());
    manager
        .store
        .write(move |db| shoal_store::test_support::seeds::worktree_path(db, &id, &path))
        .await
        .unwrap();
    let tracked = directory.join("config.toml");
    std::fs::write(&tracked, "agents.default = 'codex'\n").unwrap();
    test_support::commit(&directory, "config.toml");
    let edit = manager
        .repositories
        .edit_local_config(&*manager, &repo.id, false, Vec::new())
        .await;
    assert!(edit.is_err());
    assert_eq!(
        std::fs::read_to_string(&tracked).unwrap(),
        "agents.default = 'codex'\n"
    );
    // Settings resolve without it, so the workspace and repository go as usual.
    let settings = manager
        .repositories
        .repository_settings(&repo.id)
        .await
        .unwrap();
    let agent = settings.agents.default.as_ref().map(ToString::to_string);
    assert_ne!(agent.as_deref(), Some("codex"));
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();
    assert!(!directory.exists());
    manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn a_lease_uses_remaining_settings_when_a_worktree_setting_is_invalid() {
    use crate::{daemon::resources::ResourceRequest, hooks::HookKind};
    let (root, manager) = test_support::manager().await;
    test_support::configure(&manager, "[resources.lock]\n").await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "old".into(), None, None, None)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let request = ResourceRequest {
        mode: None,
        kind: None,
        pool: "lock".into(),
        name: "held".into(),
        resource: None,
        reason: None,
        queue: false,
    };
    manager
        .leases
        .acquire_resource(&*manager, &selector, request, Caller::root())
        .await
        .unwrap();
    std::fs::write(workspace.path.join(".shoal.toml"), "setup_cmd = \"x\"\n").unwrap();

    // Other hooks go with the ignored file.
    let pre_remove = manager
        .spaces
        .workspace_hook(&*manager, &workspace, HookKind::PreRemove);
    assert_eq!(pre_remove.await.unwrap(), None);
    let release =
        manager
            .leases
            .release_resource(&*manager, &selector, "lock".into(), "held".into());
    release.await.unwrap();
    assert_eq!(
        manager
            .leases
            .list_resources(&*manager, Some(&selector))
            .await
            .unwrap()
            .len(),
        0
    );
}

/// A registered repository whose local config is `local`.
async fn repository_with_local_config(
    local: &str,
) -> (
    tempfile::TempDir,
    std::sync::Arc<crate::daemon::Manager>,
    crate::model::Repository,
) {
    let (root, manager) = test_support::manager().await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = (manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None))
    .await
    .unwrap();
    (manager.write_local_config(&repo.id, Some(local.into())))
        .await
        .unwrap();
    (root, manager, repo)
}

/// The names of the secrets the workspace `id`'s agents receive.
async fn secret_names(
    manager: &crate::daemon::Manager,
    id: &shoal_ids::space_ids::SpaceId,
) -> Vec<String> {
    let selector = SpaceSelector::id(id);
    let catalog = manager
        .leases
        .secret_catalog(manager, &selector)
        .await
        .unwrap();
    (catalog.secrets.into_iter())
        .map(|secret| secret.name)
        .collect()
}

#[tokio::test]
async fn a_workspace_whose_file_lacks_the_checkouts_trigger_still_never_gets_its_secret() {
    let secrets = "[secrets.HOOK]\nvalue = { cmd = ['printf', 's3cret'] }\n[secrets.API_KEY]\nvalue = { cmd = ['true'] }\n";
    let (_root, manager, repo) = repository_with_local_config(secrets).await;
    let workspace = (manager.create_workspace(&repo.id, "fix".into(), None, None, None))
        .await
        .unwrap();
    // A trigger the checkout's file gained after the workspace branched.
    std::fs::write(
        repo.path.join(".shoal.toml"),
        "[triggers.labelled]\non = 'webhook'\nsecret = 'HOOK'\nsignature = 'forgejo'\n",
    )
    .unwrap();

    assert_eq!(secret_names(&manager, &workspace.id).await, ["API_KEY"]);
}

#[tokio::test]
async fn a_malformed_checkout_file_withholds_local_webhook_secrets() {
    let local = "[secrets.HOOK]\nvalue = { cmd = ['true'] }\n";
    let (_root, manager, repo) = repository_with_local_config(local).await;
    test_support::configure(&manager, "[secrets.API_KEY]\nvalue = { cmd = ['true'] }\n").await;
    let workspace = (manager.create_workspace(&repo.id, "fix".into(), None, None, None))
        .await
        .unwrap();
    std::fs::write(repo.path.join(".shoal.toml"), "[triggers.labelled\n").unwrap();

    assert_eq!(secret_names(&manager, &workspace.id).await, ["API_KEY"]);
}

#[tokio::test]
async fn skipped_resource_hooks_block_acquisition_and_release() -> anyhow::Result<()> {
    use crate::daemon::resources::ResourceRequest;
    use shoal_daemon_base::allocation::Allocation;
    let (root, manager) = test_support::manager().await;
    test_support::configure(&manager, "[resources.lock]\n").await;
    let checkout = test_support::repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "held".into(), None, None, None)
        .await?;
    let other = manager
        .create_workspace(&repo.id, "waiting".into(), None, None, None)
        .await?;
    let selector = SpaceSelector::id(&workspace.id);
    let other_selector = SpaceSelector::id(&other.id);
    let worktree_file = workspace.path.join(".shoal.toml");
    let local_file = manager.repositories.local_config_path(&repo.id).await?;
    std::fs::create_dir_all(
        local_file
            .parent()
            .ok_or_else(|| anyhow::anyhow!("local config has no parent"))?,
    )?;
    let global_file = crate::config::Config::path(&manager.paths);
    let valid = "hooks.pre_resource_release = 'release.sh'\n";
    std::fs::write(&worktree_file, valid)?;
    test_support::install_test_script(
        workspace.path.join("release.sh"),
        "#!/bin/sh\ntouch cleanup-done\n",
    );
    let request = || ResourceRequest {
        mode: None,
        kind: None,
        pool: "lock".into(),
        name: "held".into(),
        resource: None,
        reason: None,
        queue: false,
    };
    let shared_file = crate::config::repo::shared_config_path(&repo.workspaces_dir);
    std::fs::write(&shared_file, "hooks.post_resource_acquire = 7\n")?;
    let refused = manager
        .leases
        .acquire_resource(&*manager, &selector, request(), Caller::root())
        .await;
    let Err(error) = refused else {
        anyhow::bail!("invalid hook must block acquisition")
    };
    let error = format!("{error:#}");
    assert!(
        error.contains("config recovery ignored hooks.post_resource_acquire"),
        "{error}"
    );
    let leases = manager
        .leases
        .list_resources(&*manager, Some(&selector))
        .await?;
    assert_eq!(leases.len(), 0);
    std::fs::write(&shared_file, "")?;
    let acquired = manager
        .leases
        .acquire_resource(&*manager, &selector, request(), Caller::root())
        .await?;
    match acquired {
        Allocation::Granted(_) => {}
        Allocation::Busy(reason) => {
            anyhow::bail!("initial permit is busy: {reason}")
        }
        Allocation::Approval(request) => {
            anyhow::bail!("unexpected approval: {request:?}")
        }
    }
    for (file, broken, repaired) in [
        (&worktree_file, "[hooks\n", valid),
        (&worktree_file, "hooks.pre_resource_release = 7\n", valid),
        (&worktree_file, "hooks = 'broken'\n", valid),
        (&shared_file, "hooks.pre_resource_release = 7\n", ""),
        (&local_file, "hooks.pre_resource_release = 7\n", ""),
        (
            &global_file,
            "[resources.lock]\n[hooks]\npre_resource_release = 7\n",
            "[resources.lock]\n",
        ),
    ] {
        std::fs::write(file, broken)?;
        if file == &global_file {
            manager.reload_config().await?;
        }
        let released = manager
            .leases
            .release_resource(&*manager, &selector, "lock".into(), "held".into())
            .await;
        let error = released.expect_err("release must retain the permit");
        let error = format!("{error:#}");
        assert!(error.contains("config recovery ignored"), "{error}");
        assert_eq!(
            manager
                .leases
                .list_resources(&*manager, Some(&selector))
                .await?
                .len(),
            1
        );
        assert!(!workspace.path.join("cleanup-done").exists());
        std::fs::write(file, repaired)?;
        if file == &global_file {
            manager.reload_config().await?;
        }
    }
    let busy = manager
        .leases
        .acquire_resource(&*manager, &other_selector, request(), Caller::root())
        .await?;
    match busy {
        Allocation::Busy(_) => {}
        Allocation::Granted(lease) => {
            anyhow::bail!("permit {} was granted before cleanup", lease.name)
        }
        Allocation::Approval(request) => {
            anyhow::bail!("unexpected approval: {request:?}")
        }
    }
    manager
        .leases
        .release_resource(&*manager, &selector, "lock".into(), "held".into())
        .await?;
    assert!(workspace.path.join("cleanup-done").exists());
    let acquired = manager
        .leases
        .acquire_resource(&*manager, &other_selector, request(), Caller::root())
        .await?;
    match acquired {
        Allocation::Granted(_) => {}
        Allocation::Busy(reason) => {
            anyhow::bail!("permit is still busy after cleanup: {reason}")
        }
        Allocation::Approval(request) => {
            anyhow::bail!("unexpected approval: {request:?}")
        }
    }
    Ok(())
}
