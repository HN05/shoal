use super::*;
use crate::caches::Layout;
use crate::daemon::{notifications::AlertKind, scope::Caller};
use crate::daemon::{
    test_support::{manager, repository},
    workspace_files::Attacher,
};
use shoal_protocol::assignments::Done;
use shoal_protocol::space_names::SpaceSelector;
use std::sync::atomic::{AtomicUsize, Ordering};

#[tokio::test]
async fn cleanup_deletes_xcode_data_of_removed_workspaces_first() {
    let (root, manager) = manager().await;
    crate::daemon::test_support::configure(
        &manager,
        "setup.presets = ['xcode']\n[cleanup]\ngrace_minutes = 0\n",
    )
    .await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let live = manager
        .create_workspace(&repo.id, "live".into(), None, None, None)
        .await
        .unwrap();
    // A live worktree's project may be missing while it regenerates.
    let project = live.path.join("App.xcodeproj");
    let location = crate::presets::derived_data::location(&manager.paths.home).unwrap();
    let folder =
        |name, project: &Path| crate::presets::derived_data::folder(&location, name, project);
    let live = folder("App-live", &project);
    let directory = repo.workspaces_dir.as_path();
    let removed = folder("App-removed", &directory.join("gone/App.xcodeproj"));
    let elsewhere = folder("App-elsewhere", Path::new("/nonexistent/App.xcodeproj"));
    let settings = manager
        .repositories
        .repository_settings(&repo.id)
        .await
        .unwrap();
    let cache = &crate::caches::directories(&repo, &settings.caches, None).unwrap()
        [crate::presets::XCODE_CACHE];
    let unpinned = cache.join("SourcePackages/unpinned");
    std::fs::create_dir_all(&unpinned).unwrap();
    let unused = std::time::SystemTime::now() - std::time::Duration::from_secs(2 * 86_400);
    std::fs::File::open(&unpinned)
        .unwrap()
        .set_modified(unused)
        .unwrap();
    let readings = AtomicUsize::new(0);
    let low = manager.config().machine.overload.disk.cleanup_free_bytes() - 1;
    let available = |_: &Path| {
        // Deleting the Xcode data frees enough space.
        Ok(if readings.fetch_add(1, Ordering::Relaxed) == 0 {
            low
        } else {
            u64::MAX
        })
    };
    Monitor::default()
        .check(&manager, Instant::now(), &available)
        .await
        .unwrap();
    assert!(!removed.exists());
    assert!(live.exists());
    assert!(elsewhere.exists());
    assert!(!unpinned.exists());
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 1);
}

#[tokio::test]
async fn cleanup_removes_candidates_until_enough_space_is_free() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    for name in ["first", "second", "third"] {
        manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
    }
    let held = manager
        .spaces
        .workspace(&manager.named("first").await)
        .await
        .unwrap();
    let question = crate::daemon::test_support::ask(&manager, &held.id, "Keep it?").await;
    let readings = AtomicUsize::new(0);
    let low = manager.config().machine.overload.disk.cleanup_free_bytes() - 1;
    let available = |_: &Path| {
        // The first removal frees enough space.
        Ok(if readings.fetch_add(1, Ordering::Relaxed) == 0 {
            low
        } else {
            u64::MAX
        })
    };
    let start = Instant::now();
    let mut monitor = Monitor::default();
    let reset = manager.config().machine.overload.disk.reset_free_bytes();
    monitor
        .check(&manager, start, |_: &Path| Ok(reset - 1))
        .await
        .unwrap();
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 3);
    monitor.check(&manager, start, &available).await.unwrap();
    let names = |workspaces: Vec<Workspace>| {
        workspaces
            .into_iter()
            .map(|workspace| workspace.name)
            .collect::<Vec<_>>()
    };
    assert_eq!(
        names(manager.spaces.list_workspaces().await.unwrap()),
        ["first", "third"]
    );
    // That pass freed enough space, so the next low reading starts another.
    // Space above the stop threshold stops nothing.
    let above_stop = |_: &Path| Ok(manager.config().machine.overload.disk.stop_free_bytes());
    monitor.check(&manager, start, above_stop).await.unwrap();
    assert_eq!(
        names(manager.spaces.list_workspaces().await.unwrap()),
        ["first"]
    );
    // A pass that could not free enough space waits for the interval.
    crate::daemon::test_support::answer(&manager, question.number, "No").await;
    monitor.check(&manager, start, above_stop).await.unwrap();
    assert_eq!(
        names(manager.spaces.list_workspaces().await.unwrap()),
        ["first"]
    );
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, above_stop)
        .await
        .unwrap();
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());

    // Agents recover only once every filesystem has the cleanup threshold.
    let cleanup = manager.config().machine.overload.disk.cleanup_free_bytes();
    let recovered = |manager: &Manager| manager.config_state.disk_space_recovered();
    monitor
        .check(&manager, start, |_: &Path| Ok(cleanup - 1))
        .await
        .unwrap();
    assert!(!recovered(&manager));
    monitor
        .check(&manager, start, |_: &Path| Ok(cleanup))
        .await
        .unwrap();
    assert!(recovered(&manager));
    // A reload, even back to the same settings, waits for a new reading,
    // including one published after the reload from an earlier snapshot.
    let sampled = manager.config_state.generation();
    manager.reload_config().await.unwrap();
    assert!(!recovered(&manager));
    manager.config_state.publish_disk_reading(Some(sampled));
    assert!(!recovered(&manager));
    monitor
        .check(&manager, start, |_: &Path| Ok(cleanup))
        .await
        .unwrap();
    assert!(recovered(&manager));
    monitor
        .check(&manager, start, |_: &Path| {
            Err(io::Error::other("unreadable"))
        })
        .await
        .unwrap();
    assert!(!recovered(&manager));

    // Unreadable daemon state is never a healthy reading, and only a
    // deleted workspace is skipped without failing the sample.
    let unreadable = |path: &Path| sample(path, |_: &Path| Ok(u64::MAX));
    let (filesystems, complete) = unreadable(&root.path().join("missing"));
    assert!(filesystems.is_empty() && !complete);
    let mut workspace = held.clone();
    workspace.path = root.path().join("deleted");
    let complete = read_path(&mut Vec::new(), &workspace.path, false, &|_| Ok(u64::MAX));
    assert!(complete);
    let file = root.path().join("file");
    std::fs::write(&file, "").unwrap();
    workspace.path = file.join("below-a-file");
    let complete = read_path(&mut Vec::new(), &workspace.path, false, &|_| Ok(u64::MAX));
    assert!(!complete);

    // Disabled protection reads nothing and forgets its last reading.
    manager
        .config_state
        .publish_disk_reading(Some(manager.config_state.generation()));
    crate::daemon::test_support::configure(&manager, "[machine.overload.disk]\nenabled = false\n")
        .await;
    Monitor::default()
        .check(&manager, start, |_: &Path| -> io::Result<u64> {
            panic!("disabled disk protection sampled free space")
        })
        .await
        .unwrap();
    assert!(!recovered(&manager));
}

#[tokio::test]
async fn cleanup_does_not_claim_a_space_another_removal_reserves() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let idle = manager
        .create_workspace(&repo.id, "idle".into(), None, None, None)
        .await
        .unwrap();
    let removal = manager.spaces.space_removals.reserve(&idle.id).unwrap();
    // Above the stop threshold, so only cleanup runs.
    let low = manager.config().machine.overload.disk.cleanup_free_bytes() - 1;
    let (start, mut monitor) = (Instant::now(), Monitor::default());
    monitor
        .check(&manager, start, |_: &Path| Ok(low))
        .await
        .unwrap();
    assert!(idle.path.exists());
    crate::daemon::test_support::assert_no_cleanup_outcome(&manager).await;

    drop(removal);
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, |_: &Path| Ok(low))
        .await
        .unwrap();
    assert!(!idle.path.exists());
}

#[tokio::test]
async fn cleanup_empties_unused_caches_after_removing_workspaces() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let held = manager
        .create_workspace(&repo.id, "held".into(), None, None, None)
        .await
        .unwrap();
    crate::daemon::test_support::ask(&manager, &held.id, "Keep it?").await;
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    let caches = std::collections::BTreeMap::from([(
        "go".to_owned(),
        crate::config::repo::Cache::default(),
    )]);
    let go = crate::caches::directories(&repo, &caches, None).unwrap()["go"].clone();
    std::fs::write(go.join("entry"), "cached").unwrap();
    // Above the stop threshold, so only cleanup runs.
    let low = manager.config().machine.overload.disk.cleanup_free_bytes() - 1;
    Monitor::default()
        .check(&manager, Instant::now(), |_: &Path| Ok(low))
        .await
        .unwrap();
    assert!(!go.exists());
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 1);
    let notifications = manager.notifications.list(true, 10).await.unwrap();
    assert!(
        notifications
            .iter()
            .any(|notification| notification.kind == AlertKind::CachesEmptied),
        "{notifications:?}"
    );
}

#[tokio::test]
async fn cleanup_deletes_the_results_of_removed_workspaces_last() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let audit = manager
        .create_workspace(&repo.id, "audit".into(), None, None, None)
        .await
        .unwrap();
    let report = root.path().join("report.md");
    std::fs::write(&report, "No leaks").unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&audit.id),
            Done {
                results: vec![report.into()],
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    let result = manager
        .spaces
        .attached_files(&SpaceSelector::id(&audit.id))
        .await
        .unwrap()[0]
        .path()
        .unwrap()
        .to_path_buf();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&audit.id),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    assert!(result.exists(), "removal keeps results");
    // Above the stop threshold, so only cleanup runs.
    let low = manager.config().machine.overload.disk.cleanup_free_bytes() - 1;
    Monitor::default()
        .check(&manager, Instant::now(), |_: &Path| Ok(low))
        .await
        .unwrap();
    assert!(!result.exists());
    let notifications = manager.notifications.list(true, 10).await.unwrap();
    assert!(
        notifications
            .iter()
            .any(|notification| notification.kind == AlertKind::ResultsDeleted),
        "{notifications:?}"
    );
}

#[tokio::test]
async fn cleanup_reads_space_again_after_purging_leftover_caches() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let held = manager
        .create_workspace(&repo.id, "held".into(), None, None, None)
        .await
        .unwrap();
    crate::daemon::test_support::ask(&manager, &held.id, "Keep it?").await;
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    let caches = std::collections::BTreeMap::from([(
        "go".to_owned(),
        crate::config::repo::Cache::default(),
    )]);
    crate::caches::directories(&repo, &caches, None).unwrap();
    // A pass interrupted after moving the caches aside.
    let layout = Layout::of(&repo);
    layout.move_aside(&layout.plan().unwrap().unwrap()).unwrap();
    let readings = AtomicUsize::new(0);
    let critical = manager.config().machine.overload.disk.stop_free_bytes() - 1;
    let available = |_: &Path| {
        // Purging the leftovers frees enough space.
        Ok(if readings.fetch_add(1, Ordering::Relaxed) == 0 {
            critical
        } else {
            u64::MAX
        })
    };
    Monitor::default()
        .check(&manager, Instant::now(), &available)
        .await
        .unwrap();
    assert!(!layout.root().join("trash").exists());
    assert_eq!(readings.load(Ordering::Relaxed), 2);
}

#[tokio::test]
async fn failed_cleanup_still_stops_executions_on_critical_space() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let busy = manager
        .create_workspace(&repo.id, "busy".into(), None, None, None)
        .await
        .unwrap();
    for name in ["first", "second"] {
        manager
            .create_workspace(&repo.id, name.into(), None, None, None)
            .await
            .unwrap();
    }
    manager
        .agents
        .begin_execution(
            &*manager,
            busy.id.as_str(),
            None,
            crate::daemon::executions::ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    let settings = &manager.config().machine.overload.disk;
    let (critical, low) = (
        settings.stop_free_bytes() - 1,
        settings.cleanup_free_bytes() - 1,
    );
    let remaining = || async { manager.spaces.list_workspaces().await.unwrap().len() };
    let stops = || async {
        manager
            .notifications
            .list(true, 10)
            .await
            .unwrap()
            .into_iter()
            .filter(|notification| {
                matches!(
                    notification.kind,
                    AlertKind::AgentStopped | AlertKind::StopFailed
                )
            })
            .count()
    };
    let start = Instant::now();

    let readings = AtomicUsize::new(0);
    let unreadable = |_: &Path| match readings.fetch_add(1, Ordering::Relaxed) {
        0 => Ok(critical),
        _ => Err(io::Error::other("unreadable")),
    };
    let mut monitor = Monitor::default();
    monitor.check(&manager, start, &unreadable).await.unwrap();
    let status = manager.disk_status.borrow().clone().unwrap();
    assert_eq!(status.problem, DiskProblem::ReadingUnavailable);
    assert_eq!(status.path, manager.paths.state.display().to_string());
    assert_eq!(status.free_bytes, None);
    assert!(!manager.config_state.disk_space_recovered());
    assert_eq!(remaining().await, 2);
    assert_eq!(stops().await, 1);
    assert!(manager.agents.agent_queue().holds_admission());
    // The failed pass waits for the interval like one that freed too little.
    monitor
        .check(&manager, start, |_: &Path| Ok(low))
        .await
        .unwrap();
    assert_eq!(remaining().await, 2);

    // A fresh reading after the failure still stops executions.
    let readings = AtomicUsize::new(0);
    let recovered = |_: &Path| match readings.fetch_add(1, Ordering::Relaxed) {
        1 => Err(io::Error::other("unreadable")),
        _ => Ok(critical),
    };
    Monitor::default()
        .check(&manager, start, &recovered)
        .await
        .unwrap();
    assert_eq!(remaining().await, 1);
    assert_eq!(stops().await, 1);
}

#[tokio::test]
async fn space_below_32_gib_warns_running_agents_without_stopping_them() {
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
    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            workspace.id.as_str(),
            None,
            crate::daemon::executions::ExecutionKind::Command,
            Caller::root(),
        )
        .await
        .unwrap();
    manager
        .agents
        .track_agent(
            &*manager,
            &execution.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &workspace.id,
            &workspace.name,
            false,
            Duration::ZERO,
        )
        .await;
    let at_warning = 32 << 30;
    let mut monitor = Monitor::default();
    monitor
        .check(&manager, Instant::now(), |_: &Path| Ok(at_warning))
        .await
        .unwrap();
    assert!(
        manager
            .agents
            .agent_messages(&*manager, &SpaceSelector::id(&workspace.id))
            .await
            .unwrap()
            .is_empty()
    );
    monitor
        .check(&manager, Instant::now(), |_: &Path| Ok(at_warning - 1))
        .await
        .unwrap();
    let messages = manager
        .agents
        .agent_messages(&*manager, &SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    assert_eq!(messages.len(), 1);
    assert!(
        messages[0].message.contains("32.0 GiB"),
        "{}",
        messages[0].message
    );
    assert!(!*execution.stop.borrow());
    // Space above the cleanup threshold removes nothing.
    assert_eq!(manager.spaces.list_workspaces().await.unwrap().len(), 1);
}

#[tokio::test]
async fn live_status_tracks_failed_readings_cleanup_shortfalls_and_recovery() {
    let (_root, manager) = manager().await;
    let mut monitor = Monitor::default();
    let now = Instant::now();
    let cleanup = manager.config().machine.overload.disk.cleanup_free_bytes();
    monitor
        .check(&manager, now, |_| Err(io::Error::other("unavailable")))
        .await
        .unwrap();
    let status = manager.disk_status.borrow().clone().unwrap();
    assert_eq!(status.problem, DiskProblem::ReadingUnavailable);
    assert_eq!(status.free_bytes, None);
    monitor.check(&manager, now, |_| Ok(0)).await.unwrap();
    let status = manager.disk_status.borrow().clone().unwrap();
    assert_eq!(status.problem, DiskProblem::LowSpace);
    assert_eq!(status.free_bytes, Some(0));
    assert_eq!(status.reopen_bytes, cleanup);
    assert!(status.cleanup_exhausted, "{status:?}");
    monitor.check(&manager, now, |_| Ok(cleanup)).await.unwrap();
    assert_eq!(*manager.disk_status.borrow(), None);
    assert!(manager.config_state.disk_space_recovered());
}

#[tokio::test]
async fn each_disk_recovery_writes_a_new_notice_while_the_first_is_unread() {
    let (_root, manager) = manager().await;
    let mut monitor = Monitor::default();
    let now = Instant::now();
    for _ in 0..2 {
        monitor.check(&manager, now, |_| Ok(0)).await.unwrap();
        assert!(!manager.config_state.disk_space_recovered());
        for _ in 0..2 {
            monitor
                .check(&manager, now, |_| Ok(u64::MAX))
                .await
                .unwrap();
            assert!(manager.config_state.disk_space_recovered());
        }
    }
    let alerts = manager.notifications.list(true, 20).await.unwrap();
    let recoveries = alerts
        .iter()
        .filter(|alert| alert.message.contains("Disk space recovered"))
        .count();
    assert_eq!(recoveries, 2, "{alerts:?}");
}

#[tokio::test]
async fn a_failed_recovery_write_holds_admission_until_the_retry_commits() {
    use shoal_store::test_support::set_writer_read_only;

    let (_root, manager) = manager().await;
    let mut monitor = Monitor::default();
    let now = Instant::now();
    let cleanup = manager.config().machine.overload.disk.cleanup_free_bytes();
    monitor.check(&manager, now, |_| Ok(0)).await.unwrap();

    set_writer_read_only(&manager.store, true).await;
    monitor.check(&manager, now, |_| Ok(cleanup)).await.unwrap();
    let status = manager.disk_status.borrow().clone().unwrap();
    assert_eq!(status.problem, DiskProblem::StoreWriteFailed);
    assert!(manager.agents.agent_queue().holds_admission());
    assert!(!manager.config_state.disk_space_recovered());

    set_writer_read_only(&manager.store, false).await;
    monitor.check(&manager, now, |_| Ok(cleanup)).await.unwrap();
    assert_eq!(*manager.disk_status.borrow(), None);
    assert!(manager.config_state.disk_space_recovered());
    let alerts = manager.notifications.list(true, 20).await.unwrap();
    assert!(
        alerts
            .iter()
            .any(|a| a.message.contains("Disk space recovered")),
        "{alerts:?}"
    );
}

#[tokio::test]
async fn cleanup_deletes_the_least_recently_used_actions_cache_entries_first() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let repo = manager.repositories.repository(&repo.id).await.unwrap();
    let saved = |key: &str, used: i64| {
        let used = shoal_protocol::time::UnixTime::from_seconds(used);
        shoal_runner::test_support::saved_actions_entry(&repo, key, used).unwrap()
    };
    let (oldest, newer) = (saved("old", 10), saved("new", 20));
    let enough = manager.config().machine.overload.disk.cleanup_free_bytes();
    // Space is low until the oldest entry goes.
    Monitor::default()
        .check(&manager, Instant::now(), |_: &Path| {
            Ok(if oldest.exists() { enough - 1 } else { enough })
        })
        .await
        .unwrap();
    assert!(!oldest.exists());
    assert!(newer.exists());
}

#[tokio::test]
async fn commands_a_critical_disk_stops_are_news_for_the_agents_it_stopped_too() {
    let (root, manager) = manager().await;
    let checkout = repository(root.path(), "repo");
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let mut spaces = Vec::new();
    for name in ["agent", "commands"] {
        let created = manager.create_workspace(&repo.id, name.into(), None, None, None);
        let workspace = created.await.unwrap();
        let execution = (manager.agents)
            .begin_execution(
                &*manager,
                workspace.id.as_str(),
                None,
                crate::daemon::executions::ExecutionKind::Command,
                Caller::root(),
            )
            .await
            .unwrap();
        spaces.push((workspace, execution));
    }
    let (agent, execution) = &spaces[0];
    (manager.agents)
        .track_agent(
            &*manager,
            &execution.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &agent.id,
            &agent.name,
            true,
            Duration::ZERO,
        )
        .await;
    let settings = &manager.config().machine.overload.disk;
    let critical = Filesystem {
        device: 0,
        path: manager.paths.state.clone(),
        free: settings.stop_free_bytes() - 1,
    };
    let (agent, mut commands) = (agent.id.clone(), spaces.remove(1).1);
    let ending = async {
        commands.stop.changed().await.unwrap();
        let (id, kind) = (
            commands.plan.id,
            crate::daemon::executions::ExecutionKind::Command,
        );
        let finished = (manager.agents).finish_execution(&*manager, id, kind, Some(0));
        finished.await.unwrap();
    };
    let (stopped, ()) = tokio::join!(stop_executions(&manager, settings, &critical), ending);
    stopped.unwrap();
    assert!(manager.agents.running_agent_workspaces().await.is_empty());
    let unread = manager.agents.unread_messages(&agent).await.unwrap();
    let news: Vec<_> = (unread.alerts.iter())
        .filter(|alert| alert.kind == AlertKind::WorkStopped)
        .map(|alert| alert.message.as_str())
        .collect();
    let [news] = news[..] else {
        panic!("{unread:?}");
    };
    assert!(news.contains("the commands in commands ("), "{news}");
}
