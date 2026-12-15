use super::*;

#[tokio::test]
async fn reload_applies_valid_settings_and_drops_invalid_settings() {
    let (_root, manager) = crate::daemon::test_support::manager().await;
    let before = manager.config();
    crate::test_support::write_global_config(
        &manager.paths,
        "[sleep]\nenabled = false\n[machine.simulators.profiles.phone]\nruntime = 'iOS 27'\n",
    );
    manager.reload_config().await.unwrap();
    assert!(!Arc::ptr_eq(&manager.config(), &before));
    assert_eq!(manager.config().diagnostics.len(), 1);
    assert!(!manager.config().global_settings().unwrap().sleep.enabled);
    assert!(manager.config().machine.simulators.profiles.is_empty());
    crate::test_support::write_global_config(
        &manager.paths,
        "[machine.simulators]\ndefault = 'phone'\n\
             [machine.simulators.profiles.phone]\ndevice = 'iPhone 17'\n",
    );
    manager.reload_config().await.unwrap();
    assert_eq!(
        manager.config().machine.simulators.default.as_deref(),
        Some("phone")
    );
    // A snapshot taken before the reload keeps the settings it started with.
    assert_eq!(before.machine.simulators.default, None);
}

#[tokio::test]
async fn startup_and_reload_alert_once_per_unresolved_error() -> Result<()> {
    let root = tempfile::tempdir()?;
    let paths = Paths::for_test(root.path());
    crate::test_support::write_global_config(&paths, "[machine.hub]\nenabled = true\n");
    let shared = "[machine.agents.claude]\nskill_dir = '~/skills'\n[sleep]\nenabled = false\n";
    crate::test_support::write_beside_global_config(&paths, "shared/config.toml", shared);
    let manager = Manager::open(paths, Default::default(), Workers::Fake).await?;
    assert!(manager.config().machine.hub.enabled);
    assert!(!manager.config().global_settings()?.sleep.enabled);
    let alerts = || async {
        manager.notifications.list(false, 100).await.map(|alerts| {
            alerts
                .into_iter()
                .filter(|alert| alert.kind == shoal_protocol::alerts::AlertKind::ConfigIgnored)
                .collect::<Vec<_>>()
        })
    };
    let first = alerts().await?;
    assert_eq!(first.len(), 1, "{first:?}");
    manager.reload_config().await?;
    assert_eq!(alerts().await?.len(), 1);
    crate::test_support::write_beside_global_config(
        &manager.paths,
        "shared/config.toml",
        "[sleep]\nenabled = false\n",
    );
    manager.reload_config().await?;
    assert!(manager.config().diagnostics.is_empty());
    crate::test_support::write_beside_global_config(&manager.paths, "shared/config.toml", shared);
    manager.reload_config().await?;
    assert_eq!(alerts().await?.len(), 2);
    Ok(())
}
