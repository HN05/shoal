use crate::daemon::Daemon as _;
use crate::stand_in::Fixture;
use crate::stand_in::configure;
use crate::{
    presets::{self, derived_data, xcode},
    removal::{InspectionPolicy, UnsavedWork},
};
use shoal_core::test_support::{commit, repository};
use std::{fs, time::SystemTime};

#[tokio::test]
async fn cleanup_skips_a_busy_repository_and_recorded_worktrees() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    configure(
        &manager,
        "setup.presets = ['xcode']\n[cleanup]\ngrace_minutes = 0\n",
    )
    .await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut worktrees = Vec::new();
    for name in ["removed", "moved"] {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        worktrees.push(workspace.repository.worktree.path);
    }
    // A worktree moved outside Shoal keeps its record and DerivedData.
    fs::rename(&worktrees[1], root.path().join("moved")).unwrap();
    let location = derived_data::location(&manager.paths.home).unwrap();
    let directory = repo.workspaces_dir.clone();
    let left = derived_data::folder(&location, "App-gone", &directory.join("gone/App"));
    let moved = derived_data::folder(&location, "App-moved", &worktrees[1].join("App"));
    let settings = manager
        .settings()
        .repository_settings(&repo.id)
        .await
        .unwrap();
    let cache = crate::caches::directories(&repo, &settings.caches).unwrap()[presets::XCODE_CACHE]
        .join("SourcePackages/unpinned");
    fs::create_dir_all(&cache).unwrap();
    let old = SystemTime::now() - 2 * crate::workspace::xcode::CHECKOUTS_UNUSED_FOR;
    fs::File::open(&cache).unwrap().set_modified(old).unwrap();

    // Creating a workspace or merging holds the gate.
    let gate = manager.gates.lock_git(&repo.id).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &manager.named("removed").await,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(
        !manager
            .spaces
            .delete_xcode_leftovers(&*manager, &repo, |_| true)
            .await
    );
    assert!(left.exists());
    assert!(cache.exists());
    drop(gate);
    assert!(
        manager
            .spaces
            .delete_xcode_leftovers(&*manager, &repo, |_| true)
            .await
    );
    assert!(!left.exists());
    assert!(!cache.exists());
    assert!(moved.exists());
}

#[tokio::test]
async fn a_pin_file_that_cannot_be_read_stops_pruning() {
    let root = tempfile::tempdir().unwrap();
    let worktree = repository(root.path(), "repo");
    fs::write(worktree.join(xcode::PINS), "pins").unwrap();
    assert_eq!(
        crate::workspace::xcode::worktree_pins(&worktree)
            .await
            .unwrap(),
        [b"pins"]
    );
    // Reading a directory fails even for root.
    fs::remove_file(worktree.join(xcode::PINS)).unwrap();
    std::os::unix::fs::symlink(".", worktree.join(xcode::PINS)).unwrap();
    assert!(
        crate::workspace::xcode::worktree_pins(&worktree)
            .await
            .is_err()
    );
}

#[tokio::test]
async fn removal_prunes_package_checkouts_nothing_pins() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    configure(
        &manager,
        "setup.presets = ['xcode']\n[cleanup]\ngrace_minutes = 0\n",
    )
    .await;
    let checkout = repository(root.path(), "repo");
    fs::write(checkout.join(xcode::PINS), "main").unwrap();
    commit(&checkout, xcode::PINS);
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    for name in ["pinned", "removed"] {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        // A generated project is often ignored, with its pins.
        let generated = workspace
            .path
            .join("App.xcodeproj/project.xcworkspace/xcshareddata/swiftpm");
        fs::create_dir_all(&generated).unwrap();
        fs::write(generated.join(xcode::PINS), name).unwrap();
        fs::write(workspace.path.join(".gitignore"), "App.xcodeproj/\n").unwrap();
    }
    let settings = manager
        .settings()
        .repository_settings(&repo.id)
        .await
        .unwrap();
    let cache =
        crate::caches::directories(&repo, &settings.caches).unwrap()[presets::XCODE_CACHE].clone();
    let checkouts = |pins: &str| {
        cache
            .join("SourcePackages")
            .join(xcode::checkouts_key(pins.as_bytes()))
    };
    let old = SystemTime::now() - 2 * crate::workspace::xcode::CHECKOUTS_UNUSED_FOR;
    for pins in ["main", "pinned", "removed", "recent"] {
        fs::create_dir_all(checkouts(pins)).unwrap();
        if pins != "recent" {
            let directory = fs::File::open(checkouts(pins)).unwrap();
            directory.set_modified(old).unwrap();
        }
    }
    manager
        .spaces
        .remove_selected(
            &*manager,
            &manager.named("removed").await,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(!checkouts("removed").exists());
    for kept in ["main", "pinned", "recent"] {
        assert!(checkouts(kept).exists(), "{kept} kept");
    }
}

#[tokio::test]
async fn removal_deletes_the_workspaces_derived_data_under_the_xcode_preset() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    configure(
        &manager,
        "setup.presets = ['xcode']\n[cleanup]\ngrace_minutes = 0\n",
    )
    .await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let location = derived_data::location(&manager.paths.home).unwrap();
    let mut folders = Vec::new();
    for name in ["first", "second"] {
        let workspace = manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
        let project = workspace.path.join("app/App.xcodeproj");
        folders.push(derived_data::folder(
            &location,
            &format!("App-{name}"),
            &project,
        ));
    }
    let remove = |name| {
        manager.spaces.remove_selected(
            &*manager,
            name,
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
    };
    let first = manager.named("first").await;
    remove(&first).await.unwrap();
    assert!(!folders[0].exists());
    assert!(folders[1].exists());
    configure(&manager, "[cleanup]\ngrace_minutes = 0\n").await;
    let second = manager.named("second").await;
    remove(&second).await.unwrap();
    assert!(folders[1].exists(), "kept without the preset");
}
