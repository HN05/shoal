use super::*;
use crate::daemon::{
    disk::{CLEANUP_INTERVAL, Monitor},
    executions::ExecutionKind,
    scope::Caller,
    test_support::{
        configure, manager,
        seeds::{NO_PRESSURE, admitting, seeded},
    },
};
use shoal_protocol::{
    events::{EventItem, SpaceEvent},
    model::EventCause,
};
use std::{fs, path::PathBuf, sync::Arc, time::Duration};
use tokio::time::Instant;

#[test]
fn only_workspaces_on_the_low_filesystem_are_candidates() {
    let workspace =
        |name| shoal_protocol::test_support::workspace(name, "repo", name, Path::new(name));
    let (low, other) = (workspace("low"), workspace("other"));
    let spaces = candidates(12, [(8, &other), (12, &low)].into_iter());
    assert_eq!(spaces.len(), 1);
    assert_eq!(spaces[0].id, low.id);
}

async fn seeded_workspaces(manager: &Arc<Manager>, root: &Path, names: &[&str]) -> Vec<Workspace> {
    configure(manager, NO_PRESSURE).await;
    let (_, repo) = seeded(manager, root, "#!/bin/sh\nmkdir -p out/seed\n").await;
    {
        let _admission = admitting(manager);
        manager.repositories.refresh_seeds(&**manager).await;
    }
    configure(manager, "[cleanup]\ngrace_minutes = 0\n").await;
    let mut result = Vec::new();
    for name in names {
        let ws = manager
            .create_workspace(&repo.id, (*name).into(), None, None, None)
            .await
            .unwrap();
        assert!(ws.path.join("out/seed").is_dir(), "{}", ws.path.display());
        result.push(ws);
    }
    result
}

// The estimate counts each path, so hard links keep a GiB-sized test small.
fn output(ws: &Workspace, gib: u64) -> PathBuf {
    let dir = ws.path.join("out");
    let file = dir.join("extra");
    fs::write(&file, vec![1; 4 << 20]).unwrap();
    let bytes = file.metadata().unwrap().blocks() * 512;
    for index in 1..(gib << 30).div_ceil(bytes) {
        fs::hard_link(&file, dir.join(index.to_string())).unwrap();
    }
    file
}

#[tokio::test]
async fn resets_stop_at_the_target_before_removal_and_share_one_alert() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let workspaces = seeded_workspaces(&manager, root.path(), &["small", "large", "middle"]).await;
    let small = output(&workspaces[0], 1);
    let large = output(&workspaces[1], 3);
    let middle = output(&workspaces[2], 2);
    let disk = &manager.config().machine.overload.disk;
    let available = |_: &Path| {
        Ok(if large.exists() {
            assert!(middle.exists());
            disk.cleanup_free_bytes() - 1
        } else if middle.exists() {
            disk.reset_free_bytes() - 1
        } else {
            disk.reset_free_bytes()
        })
    };
    Monitor::default()
        .check(&manager, Instant::now(), available)
        .await?;
    assert!(!large.exists() && !middle.exists() && small.exists());
    assert_eq!(manager.spaces.list_workspaces().await?.len(), 3);
    let alerts = manager.notifications.list(true, 10).await?;
    let summaries: Vec<_> = alerts
        .iter()
        .filter(|a| a.kind == AlertKind::DiskOutputsReset)
        .collect();
    let [alert] = summaries.as_slice() else {
        panic!("{alerts:?}")
    };
    let message = &alert.message;
    assert!(
        message.contains("large, middle") && message.contains("5.0 GiB"),
        "{message}"
    );
    Ok(())
}

#[tokio::test]
async fn measurements_survive_repeated_passes_until_a_command_runs() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["feature"]).await;
    let ws = &spaces[0];
    let mut monitor = Monitor::default();
    let start = Instant::now();
    let low = manager.config().machine.overload.disk.reset_free_bytes() - 1;
    let available = |_: &Path| Ok(low);
    monitor.check(&manager, start, available).await?;
    let extra = output(ws, 1);
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(extra.exists());
    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            ws.id.as_str(),
            crate::process::identity::capture(std::process::id())?,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await?;
    manager
        .agents
        .finish_execution(
            &*manager,
            execution.plan.id,
            ExecutionKind::Command,
            Some(0),
        )
        .await?;
    monitor
        .check(&manager, start + 2 * CLEANUP_INTERVAL, available)
        .await?;
    assert!(!extra.exists());
    assert!(ws.path.join("out/seed").is_dir());
    Ok(())
}

#[tokio::test]
async fn a_disk_stop_leaves_the_agents_output_for_the_next_pass() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["busy"]).await;
    let ws = &spaces[0];
    let extra = output(ws, 1);
    let execution = manager
        .agents
        .begin_execution(
            &*manager,
            ws.id.as_str(),
            crate::process::identity::capture(std::process::id())?,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await?;
    let id = &execution.plan.id;
    manager
        .agents
        .track_agent(
            &*manager,
            id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &ws.id,
            &ws.name,
            true,
            Duration::ZERO,
        )
        .await;
    let disk = &manager.config().machine.overload.disk;
    let available = |_: &Path| {
        Ok(if extra.exists() {
            0
        } else {
            disk.cleanup_free_bytes()
        })
    };
    let start = Instant::now();
    let mut monitor = Monitor::default();
    monitor.check(&manager, start, available).await?;
    assert!(*execution.stop.borrow());
    assert!(extra.exists());
    assert!(!manager.config_state.disk_space_recovered());
    let pause = manager
        .agents
        .pause_agent_execution(&*manager, id, &ws.id, Duration::ZERO)
        .await?;
    assert_eq!(pause, shoal_agents::control::Pause::Paused);
    manager.agents.queue_agent_restore(&*manager, id).await?;
    let _waiting = manager.agents.agent_queue().link_restore(id);
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(!extra.exists());
    assert!(manager.config_state.disk_space_recovered());
    let events = manager.space_events(None, 100).await?;
    let logged = events.iter().any(|entry| {
        let EventItem::Event(item) = entry else {
            return false;
        };
        item.details.space_id == ws.id
            && item.details.cause == Some(EventCause::DiskSpace)
            && matches!(item.details.event, SpaceEvent::OutputsReset { .. })
    });
    assert!(logged, "{events:?}");
    let alerts = shoal_daemon_base::alerts::unread_of(&manager.store.state(), Some(&ws.id));
    let reset = alerts
        .iter()
        .find(|a| a.kind() == AlertKind::OutputsReset)
        .expect("reset alert");
    assert!(!reset.wakes, "{}", reset.message());
    Ok(())
}
