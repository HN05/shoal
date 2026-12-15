use super::*;
use crate::{
    config::{
        overload::Overload,
        repo::{Cache, CacheScope},
    },
    daemon::test_support::{manager, repository},
};
use shoal_protocol::{
    cleanup::{Emptying, machine::Pressure},
    test_support::execution,
};
use shoal_store::test_support::seeds;
use std::collections::BTreeMap;

#[test]
fn pressure_follows_the_destination_settings_and_missing_samples_stay_unknown() {
    let mut settings = Overload::default();
    settings.disk.stop_free_gib = 1;
    for (gib, expected) in [
        (0, Pressure::Stop),
        (1, Pressure::Cleanup),
        (5, Pressure::Warning),
        (10, Pressure::Reset),
        (20, Pressure::Clear),
    ] {
        assert_eq!(disks::pressure(&settings, Some(gib << 30)), expected);
    }
    settings.warning.enabled = false;
    assert_eq!(disks::pressure(&settings, Some(6 << 30)), Pressure::Reset);
    settings.disk.enabled = false;
    assert_eq!(disks::pressure(&settings, Some(0)), Pressure::Disabled);
    assert_eq!(disks::pressure(&settings, None), Pressure::Unknown);
}

#[tokio::test]
async fn a_build_starting_after_preview_keeps_its_caches() -> Result<()> {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    let ws = manager
        .create_workspace(&repo.id, "work".into(), None, None, None)
        .await?;
    let path = cache_file(&repo)?;
    let preview = run(&manager, Caller::root(), caches(None)).await?;
    assert!(path.exists());
    let recovery = preview.recovery.unwrap();
    assert!(recovery.plan.caches.contains_key(&repo.id), "{recovery:?}");
    assert!(
        recovery.cache_estimates.contains_key(&repo.id),
        "{recovery:?}"
    );
    let build = execution("build", ws.id.as_str());
    manager
        .store
        .write(move |tx| seeds::execution(tx, &build))
        .await?;
    let report = run(&manager, Caller::root(), caches(Some(recovery.plan))).await?;
    assert!(
        matches!(report.caches[0].emptying, Emptying::Busy { .. }),
        "{report:?}"
    );
    assert!(path.exists());
    Ok(())
}

fn cache_file(repo: &shoal_protocol::model::Repository) -> Result<PathBuf> {
    let configured = BTreeMap::from([(
        "go".into(),
        Cache {
            scope: CacheScope::Shared,
        },
    )]);
    let path = crate::caches::directories(repo, &configured)?["go"].join("file");
    std::fs::write(&path, vec![1; 8192])?;
    Ok(path)
}

fn caches(confirmed: Option<shoal_protocol::cleanup::machine::Plan>) -> Request {
    Request {
        machine: None,
        requester: 0,
        repository: None,
        resource: Resource::Caches,
        confirmed,
    }
}

#[tokio::test]
async fn a_changed_cache_fails_independently_and_new_repositories_stay_untouched() -> Result<()> {
    let (root, manager) = manager().await;
    let prepare = async |name: &str| {
        let checkout = repository(root.path(), name);
        let repo = manager
            .repositories
            .register(checkout.to_str().unwrap().into(), None, None)
            .await?;
        cache_file(&repo)
    };
    let original = prepare("one").await?;
    let changed = prepare("two").await?;
    let preview = run(&manager, Caller::root(), caches(None)).await?;
    let plan = preview.recovery.unwrap().plan;
    let new = prepare("three").await?;
    let extra = changed.parent().unwrap().with_file_name("extra");
    std::fs::create_dir(&extra)?;
    let result = run(&manager, Caller::root(), caches(Some(plan))).await?;
    assert_eq!(result.caches.len(), 2, "{result:?}");
    assert!(
        result
            .caches
            .iter()
            .any(|row| matches!(row.emptying, Emptying::Failed { .. })),
        "{result:?}"
    );
    assert!(!original.exists());
    assert!(changed.exists());
    assert!(extra.exists());
    assert!(new.exists());
    Ok(())
}

#[tokio::test]
async fn machine_cleanup_previews_and_retries_an_interrupted_cache_deletion() -> Result<()> {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await?;
    cache_file(&repo)?;
    let layout = crate::caches::Layout::of(&repo);
    drop(layout.move_aside(&layout.plan()?.unwrap())?);
    let preview = run(&manager, Caller::root(), caches(None)).await?;
    let recovery = preview.recovery.unwrap();
    let batch = recovery.plan.caches[&repo.id].inodes.keys().next().unwrap();
    let file = layout.root().join(batch).join("go/file");
    assert!(file.is_file());
    let result = run(&manager, Caller::root(), caches(Some(recovery.plan))).await?;
    assert!(
        matches!(result.caches[0].emptying, Emptying::Emptied { .. }),
        "{result:?}"
    );
    assert!(!file.exists());
    Ok(())
}
