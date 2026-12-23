use shoal_core::test_support::{git, repository};
use shoal_protocol::{alerts::AlertKind, protocol::ConfigTarget, space_names::SpaceSelector};

use crate::stand_in::Fixture;

#[tokio::test]
async fn an_unrecorded_worktree_where_the_local_config_belongs_is_never_local_config() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let local = repositories.local_config_path(&repo.id).await.unwrap();
    let directory = local.parent().unwrap().to_path_buf();
    let _ = std::fs::remove_dir(&directory);
    let added = [
        "worktree",
        "add",
        "-b",
        "other",
        directory.to_str().unwrap(),
    ];
    git(&repo.path, &added);
    let edit = repositories.edit_local_config(&*fixture.daemon, &repo.id, false, Vec::new());
    assert!(edit.await.is_err());
    assert!(!directory.join("config.toml").exists());
    repositories.repository_settings(&repo.id).await.unwrap();
}

#[tokio::test]
async fn a_checkout_where_the_local_config_belongs_gets_its_own_directory() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let root = fixture.root_dir();
    std::fs::create_dir_all(root.join("project")).unwrap();
    let checkout = repository(&root.join("project"), ".shoal");
    let repo = repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let local = repositories.local_config_path(&repo.id).await.unwrap();
    let checkout = std::fs::canonicalize(&checkout).unwrap();
    assert!(!local.starts_with(&checkout), "{}", local.display());
}

#[tokio::test]
async fn no_checkout_registers_where_another_repositorys_local_config_belongs() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let checkout = repository(fixture.root.path(), "project");
    let project = repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let local = repositories.local_config_path(&project.id).await.unwrap();
    let directory = local.parent().unwrap();
    std::fs::create_dir_all(directory).unwrap();
    let other = repository(directory, "other");
    let registered = repositories
        .register(other.to_str().unwrap().into(), None, None)
        .await;
    assert!(registered.is_err());
    let cloned = repositories
        .register(
            "https://example.test/team/other.git".into(),
            None,
            Some(directory.join("clone")),
        )
        .await;
    assert!(cloned.is_err());
    assert!(!directory.join("clone").exists());
}

#[tokio::test]
async fn a_workspace_in_a_stalled_directory_refuses_its_layers_without_reading_them() {
    let fixture = Fixture::new().await;
    let repo = (fixture.register(repository(fixture.root.path(), "repo").display())).await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    // Reading this file fails with a parse error, so the stall error shows
    // the read never ran.
    std::fs::write(workspace.path.join(".shoal.toml"), "not toml [").unwrap();
    fixture.file_access.stall_rechecking(&workspace.path);
    let (repositories, daemon) = (&fixture.repositories, &*fixture.daemon);
    let target = || ConfigTarget::Space(SpaceSelector::id(&workspace.id));

    let error = (repositories.config_layers_for(daemon, target()).await).unwrap_err();
    let directory = workspace.path.parent().unwrap().display().to_string();
    let error = format!("{error:#}");
    assert!(
        error.starts_with(&format!("file access in {directory} timed out")),
        "{error}"
    );
    let settings = repositories.workspace_settings(daemon, &workspace).await;
    let settings = format!("{:#}", settings.unwrap_err());
    assert!(settings.contains("timed out"), "{settings}");

    // Once access recovers, the file is read and ignored as rejected, and
    // the layers say why.
    fixture.file_access.recover_at(&workspace.path);
    let layers = repositories.config_layers_for(daemon, target()).await;
    let diagnostics = layers.unwrap().diagnostics;
    assert_eq!(diagnostics.len(), 1, "{diagnostics:?}");
    assert!(diagnostics[0].setting.is_empty(), "{diagnostics:?}");
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
}

async fn ignored_configs(fixture: &Fixture) -> Vec<String> {
    let unread = fixture.repositories.notifications.list(true, 50).await;
    (unread.unwrap().into_iter())
        .filter(|notification| notification.kind == AlertKind::ConfigIgnored)
        .map(|notification| notification.message)
        .collect()
}

async fn mark_all_read(fixture: &Fixture) {
    let notifications = &fixture.repositories.notifications;
    let unread = notifications.list(true, 50).await.unwrap();
    let read = (unread.iter())
        .map(shoal_protocol::alerts::MarkedAlert::of)
        .collect();
    notifications.mark_read(read).await.unwrap();
}

#[tokio::test]
async fn a_worktree_file_the_format_rejects_is_ignored_and_reported_once_per_error() {
    let fixture = Fixture::new().await;
    let repo = (fixture.register(repository(fixture.root.path(), "repo").display())).await;
    let local = "[cleanup.auto]\nidle_minutes = 3\n";
    fixture.write_local_config(&repo.id, local).await;
    let workspace = fixture.record_workspace(&repo, "old", None).await;
    let file = workspace.path.join(".shoal.toml");
    std::fs::write(&file, "setup_cmd = \"scripts/setup.sh\"\n").unwrap();
    let settings = || (fixture.repositories).workspace_settings(&*fixture.daemon, &workspace);

    // The other layers still apply.
    assert_eq!(settings().await.unwrap().cleanup.auto.idle_minutes, 3);
    let reported = ignored_configs(&fixture).await;
    assert_eq!(reported.len(), 1);
    assert!(reported[0].contains("setup_cmd"), "{reported:?}");

    // Once read, the same error is not reported again.
    mark_all_read(&fixture).await;
    settings().await.unwrap();
    assert!(ignored_configs(&fixture).await.is_empty());

    // Another error is.
    std::fs::write(&file, "[setup]\ncmd = \"scripts/setup.sh\"\n").unwrap();
    settings().await.unwrap();
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
    mark_all_read(&fixture).await;

    // A file the format accepts in between makes the next rejection new.
    std::fs::write(&file, "").unwrap();
    settings().await.unwrap();
    std::fs::write(&file, "[setup]\ncmd = \"scripts/setup.sh\"\n").unwrap();
    settings().await.unwrap();
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
}

/// A chat's config is its repository's, read from the registered checkout,
/// even for a chat in a workspace's worktree, whose file is the workspace's.
#[tokio::test]
async fn a_chats_layers_are_its_repositorys() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = fixture.register(checkout.display()).await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    std::fs::write(checkout.join(".shoal.toml"), "[sleep]\nenabled = false\n").unwrap();
    let worktree_file = "[sleep]\nenabled = true\n";
    std::fs::write(workspace.path.join(".shoal.toml"), worktree_file).unwrap();
    let chat = fixture.record_chat_in(&workspace);

    let read = |id: &shoal_ids::space_ids::SpaceId| {
        let target = ConfigTarget::Space(SpaceSelector::id(id));
        (fixture.repositories).config_layers_for(&*fixture.daemon, target)
    };
    let chat = read(&chat.id).await.unwrap();
    let workspace = read(&workspace.id).await.unwrap();
    assert_eq!(chat.worktree_file.sleep.enabled, Some(false));
    assert_eq!(workspace.worktree_file.sleep.enabled, Some(true));
}

#[tokio::test]
async fn the_files_of_a_target_are_those_its_layers_read() {
    let fixture = Fixture::new().await;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = fixture.register(checkout.display()).await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    let chat = fixture.record_chat_in(&workspace);
    let local = fixture
        .repositories
        .local_config_path(&repo.id)
        .await
        .unwrap();
    let repository_dir = local.parent().and_then(|shoal| shoal.parent());

    let files = |target| (fixture.repositories).config_files_for(&*fixture.daemon, target);
    let space = |id: &shoal_ids::space_ids::SpaceId| ConfigTarget::Space(SpaceSelector::id(id));
    let of_workspace = files(space(&workspace.id)).await.unwrap();
    let of_chat = files(space(&chat.id)).await.unwrap();
    let of_repository = files(ConfigTarget::Repository(repo.id.clone().into()));
    assert_eq!(of_workspace.worktree, Some(workspace.path.clone()));
    assert_eq!(of_chat.worktree, Some(repo.path.clone()));
    assert_eq!(of_repository.await.unwrap(), of_chat);
    assert_eq!(of_workspace.repository.as_deref(), repository_dir);
    assert_eq!(of_chat.repository.as_deref(), repository_dir);
    let global = files(ConfigTarget::Global).await.unwrap();
    assert_eq!(global, Default::default());
}

#[tokio::test]
async fn invalid_local_fields_preserve_valid_settings_and_a_fix_applies_on_next_read()
-> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    let repo = fixture
        .register(repository(fixture.root.path(), "repo").display())
        .await;
    let local =
        "[cleanup.auto]\nenabled = false\nidle_minutes = 'bad'\n[permissions]\npush = 'invalid'\n";
    fixture.write_local_config(&repo.id, local).await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    let settings = fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    assert!(!settings.cleanup.auto.enabled);
    assert_eq!(settings.cleanup.auto.idle_minutes, 10);
    assert_eq!(settings.diagnostics.len(), 2, "{:?}", settings.diagnostics);
    let path = fixture.repositories.local_config_path(&repo.id).await?;
    assert_eq!(std::fs::read_to_string(&path)?, local);
    assert_eq!(ignored_configs(&fixture).await.len(), 2);
    mark_all_read(&fixture).await;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    assert!(ignored_configs(&fixture).await.is_empty());
    assert!(
        fixture
            .repositories
            .edit_local_config(&*fixture.daemon, &repo.id, false, Vec::new())
            .await
            .is_err()
    );
    fixture
        .write_local_config(
            &repo.id,
            "[cleanup.auto]\nenabled = false\nidle_minutes = 15\n",
        )
        .await;
    let settings = fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    assert_eq!(settings.cleanup.auto.idle_minutes, 15);
    assert!(
        settings.diagnostics.is_empty(),
        "{:?}",
        settings.diagnostics
    );
    fixture.write_local_config(&repo.id, local).await;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    assert_eq!(ignored_configs(&fixture).await.len(), 2);
    Ok(())
}

#[tokio::test]
async fn recreating_a_deleted_worktree_config_reports_the_error_again() -> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    let repo = fixture
        .register(repository(fixture.root.path(), "repo").display())
        .await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    let file = workspace.path.join(".shoal/config.toml");
    std::fs::create_dir_all(workspace.path.join(".shoal"))?;
    std::fs::write(&file, "unknown = true\n")?;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
    mark_all_read(&fixture).await;
    std::fs::remove_file(&file)?;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    std::fs::write(&file, "unknown = true\n")?;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &workspace)
        .await?;
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_local_file_error_alerts_once_across_workspaces_and_again_after_repair()
-> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    let repo = fixture
        .register(repository(fixture.root.path(), "repo").display())
        .await;
    let one = fixture.record_workspace(&repo, "one", None).await;
    let two = fixture.record_workspace(&repo, "two", None).await;
    let bad = "[sleep]\nenabled = 'invalid'\n";
    fixture.write_local_config(&repo.id, bad).await;
    for workspace in [&one, &two] {
        fixture
            .repositories
            .workspace_settings(&*fixture.daemon, workspace)
            .await?;
    }
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
    mark_all_read(&fixture).await;
    fixture.write_local_config(&repo.id, "").await;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &two)
        .await?;
    fixture.write_local_config(&repo.id, bad).await;
    fixture
        .repositories
        .workspace_settings(&*fixture.daemon, &one)
        .await?;
    assert_eq!(ignored_configs(&fixture).await.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_skipped_local_trigger_withholds_its_secret_from_workspaces_and_chats()
-> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    let repo = fixture
        .register(repository(fixture.root.path(), "repo").display())
        .await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    let chat = fixture.record_chat_in(&workspace);
    let secrets = "[secrets.HOOK]\nvalue = 'signing-key'\n[secrets.API_KEY]\nvalue = 'api-key'\n";
    let broken = format!("{secrets}[triggers.hook]\non = 'webhook'\nsecret = 'HOOK'\n");
    fixture.write_local_config(&repo.id, &broken).await;
    for target in [
        shoal_protocol::model::Space::from(workspace.clone()),
        chat.clone(),
    ] {
        let settings = fixture
            .repositories
            .space_settings(&*fixture.daemon, &target)
            .await?;
        assert_eq!(
            settings
                .agent_secrets
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            ["API_KEY"]
        );
    }
    fixture.write_local_config(&repo.id, secrets).await;
    let settings = fixture
        .repositories
        .space_settings(&*fixture.daemon, &chat)
        .await?;
    assert!(settings.agent_secrets.contains_key("HOOK"));
    Ok(())
}

#[tokio::test]
async fn a_chats_broken_checkout_keeps_signing_credentials_out_of_agent_settings()
-> anyhow::Result<()> {
    let fixture = Fixture::new().await;
    fixture.configure("[secrets.GLOBAL]\nvalue = 'global-key'\n");
    let repo = fixture
        .register(repository(fixture.root.path(), "repo").display())
        .await;
    let workspace = fixture.record_workspace(&repo, "worker", None).await;
    let chat = fixture.record_chat_in(&workspace);
    fixture
        .write_local_config(
            &repo.id,
            "[secrets.HOOK]\nvalue = 'signing-key'\n[secrets.API_KEY]\nvalue = 'api-key'\n",
        )
        .await;
    for (text, expected) in [
        (
            "[triggers.hook]\non = 'webhook'\nsecret = 'HOOK'\n",
            vec!["API_KEY", "GLOBAL"],
        ),
        ("[triggers.hook\n", vec!["GLOBAL"]),
    ] {
        std::fs::write(repo.path.join(".shoal.toml"), text)?;
        let settings = fixture
            .repositories
            .space_settings(&*fixture.daemon, &chat)
            .await?;
        assert_eq!(
            settings
                .agent_secrets
                .keys()
                .map(String::as_str)
                .collect::<Vec<_>>(),
            expected
        );
    }
    Ok(())
}

#[tokio::test]
async fn kept_settings_follow_every_change_and_stand_without_one() {
    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let checkout = repository(fixture.root.path(), "project");
    let repo = repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let kept = async || {
        let config = repositories.config();
        let kept = repositories.kept_checkout(&repo, &config).await.unwrap();
        kept.expect("the checkout's settings are kept")
    };
    let limit = async || {
        let settings = repositories.repository_settings(&repo.id).await.unwrap();
        settings.agents.max_heavy_running
    };
    let first = kept().await;
    assert!(std::sync::Arc::ptr_eq(&first, &kept().await));

    let file = repo.path.join(".shoal.toml");
    std::fs::write(&file, "[agents]\nmax_heavy_running = 3\n").unwrap();
    assert!(!std::sync::Arc::ptr_eq(&first, &kept().await));
    let three = limit().await;
    // The same size, and within the clock's resolution of the write before.
    std::fs::write(&file, "[agents]\nmax_heavy_running = 4\n").unwrap();
    assert_ne!(limit().await, three);

    // The local config wins over the checkout's file.
    let local = repositories.local_config_path(&repo.id).await.unwrap();
    std::fs::create_dir_all(local.parent().unwrap()).unwrap();
    std::fs::write(&local, "[agents]\nmax_heavy_running = 3\n").unwrap();
    assert_eq!(limit().await, three);
    std::fs::remove_file(&local).unwrap();
    std::fs::remove_file(&file).unwrap();
    let unset = limit().await;
    fixture.configure("[agents]\nmax_heavy_running = 3\n");
    assert_eq!(limit().await, three);
    assert_ne!(unset, three);
}
