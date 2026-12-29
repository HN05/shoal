use super::*;
use crate::daemon::{
    disk::{CLEANUP_INTERVAL, Monitor},
    executions::ExecutionKind,
    scope::Caller,
    test_support::{configure, manager, overload::output, seeds::output_seed},
};
use shoal_protocol::{
    cleanup::OutputSkip,
    events::{EventItem, SpaceEvent},
    model::EventCause,
};
use shoal_repositories::seed::reset::DiskResets;
use std::{sync::Arc, time::Duration};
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
    let repo = output_seed(manager, root).await;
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
async fn forty_gib_free_resets_outputs_unwarned_unless_configured_otherwise() -> anyhow::Result<()>
{
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["idle", "busy"]).await;
    let (idle, busy) = (&spaces[0], &spaces[1]);
    let _agent = running_agent(&manager, busy).await?;
    let warnings = || async {
        let busy = shoal_protocol::space_names::SpaceSelector::id(&busy.id);
        let mut messages = manager.agents.agent_messages(&*manager, &busy).await?;
        messages.retain(|message| message.kind == AlertKind::LoadWarning);
        anyhow::Ok(messages)
    };
    let available = |_: &Path| Ok(40 << 30);
    let mut monitor = Monitor::default();
    let start = Instant::now();

    let extra = output(idle, 1);
    monitor.check(&manager, start, available).await?;
    assert!(!extra.exists(), "{}", extra.display());
    assert!(warnings().await?.is_empty());

    configure(
        &manager,
        "[cleanup]\ngrace_minutes = 0\n[machine.overload.disk]\nreset_free_gib = 30\n\
         [machine.overload.warning]\ndisk_free_gib = 41\n",
    )
    .await;
    let extra = output(idle, 1);
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(extra.exists(), "{}", extra.display());
    assert_eq!(warnings().await?.len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_stalled_directory_waits_for_recovery_before_output_reset() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["stalled"]).await;
    let ws = &spaces[0];
    let extra = output(ws, 1);
    let mut monitor = Monitor::default();
    let start = Instant::now();
    let low = manager.config().machine.overload.disk.reset_free_bytes() - 1;
    let available = |_: &Path| Ok(low);

    manager.file_access.stall_rechecking(&ws.path);
    assert!(accessible_workspaces(&manager, &spaces).await.is_empty());
    monitor.check(&manager, start, available).await?;
    assert!(extra.exists(), "{}", extra.display());

    manager.file_access.recover_at(&ws.path);
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(!extra.exists(), "{}", extra.display());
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
    let execution = command(&manager, ws).await?;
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
async fn refreshing_a_copy_without_setup_invalidates_its_output_estimate() -> anyhow::Result<()> {
    use crate::daemon::workspace::NewWorkspace;
    use crate::protocol::{CopySource, CreationOptions};
    use shoal_protocol::space_names::SpaceSelector;
    use std::fs;

    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["source"]).await;
    let source = &spaces[0];
    fs::write(source.path.join(".gitignore"), "out/\n")?;
    let copy = manager
        .spaces
        .create_copy(
            &*manager,
            source.repository_id().into(),
            &CopySource {
                workspace: SpaceSelector::id(&source.id),
                checkpoint: None,
            },
            Some("copy".into()),
            NewWorkspace {
                options: CreationOptions {
                    skip_setup: true,
                    ..Default::default()
                },
                ..Default::default()
            },
        )
        .await?;
    let mut monitor = Monitor::default();
    let start = Instant::now();
    let low = manager.config().machine.overload.disk.reset_free_bytes() - 1;
    let available = |_: &Path| Ok(low);
    monitor.check(&manager, start, available).await?;

    fs::write(source.path.join("tracked"), "changed")?;
    fs::write(source.path.join("out/extra"), vec![1; 4 << 20])?;
    let refreshed = manager
        .spaces
        .refresh_workspace(&*manager, &SpaceSelector::id(&copy.id), Caller::root())
        .await?;
    assert!(!refreshed.up_to_date && !refreshed.setup, "{refreshed:?}");
    let extra = copy.path.join("out/extra");
    crate::daemon::test_support::overload::link_output(&extra, 1);
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(!extra.exists(), "{}", extra.display());
    assert!(copy.path.join("out/seed").is_dir());
    Ok(())
}

async fn command(
    manager: &Manager,
    ws: &Workspace,
) -> anyhow::Result<shoal_agents::executions::StartedExecution> {
    manager
        .agents
        .begin_execution_placed(
            manager,
            &shoal_protocol::space_names::SpaceSelector::id(&ws.id),
            crate::process::identity::capture(std::process::id())?,
            ExecutionKind::Command,
            Caller::root(),
            shoal_agents::executions::ExecutionRequest {
                shoal_run: true,
                ..Default::default()
            },
        )
        .await
}

async fn running_agent(
    manager: &Manager,
    ws: &Workspace,
) -> anyhow::Result<shoal_agents::executions::StartedExecution> {
    let execution = manager
        .agents
        .begin_execution(
            manager,
            ws.id.as_str(),
            None,
            ExecutionKind::Command,
            Caller::root(),
        )
        .await?;
    manager
        .agents
        .track_agent(
            manager,
            &execution.plan.id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &ws.id,
            &ws.name,
            false,
            Duration::ZERO,
        )
        .await;
    Ok(execution)
}

async fn stopped_agent<'a>(
    manager: &'a Manager,
    ws: &Workspace,
    monitor: &mut Monitor,
    start: Instant,
) -> anyhow::Result<shoal_agents::queue::RestoreLink<'a>> {
    let execution = manager
        .agents
        .begin_execution(
            manager,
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
            manager,
            id,
            &shoal_protocol::executions::TrackedAgent::named("claude"),
            &ws.id,
            &ws.name,
            true,
            Duration::ZERO,
        )
        .await;
    monitor.check(manager, start, |_| Ok(0)).await?;
    assert!(*execution.stop.borrow());
    assert!(!manager.config_state.disk_space_recovered());
    let pause = manager
        .agents
        .pause_agent_execution(manager, id, &ws.id, Duration::ZERO)
        .await?;
    assert_eq!(pause, shoal_agents::control::Pause::Paused);
    manager.agents.queue_agent_restore(manager, id).await?;
    Ok(manager.agents.agent_queue().link_restore(id))
}

async fn plan_reset(manager: &Manager, ws: &Workspace) -> DiskResets {
    manager
        .repositories
        .plan_disk_resets(
            manager,
            vec![Space::from(ws.clone())],
            &mut Measurements::default(),
        )
        .await
}

async fn assert_execution_blocks_reset(manager: &Manager, mut plans: DiskResets, extra: &Path) {
    let report = manager
        .repositories
        .reset_next_output(manager, &mut plans, 0, 1 << 30)
        .await
        .expect("planned reset");
    assert!(
        matches!(
            report.outcome,
            OutputOutcome::Skipped(OutputSkip::Execution(_))
        ),
        "{report:?}"
    );
    assert!(extra.exists(), "{}", extra.display());
}

#[tokio::test]
async fn a_command_starting_after_planning_blocks_the_reset() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["building", "reader"]).await;
    let reader = spaces[1].id.clone();
    let tree = spaces[0].repository.worktree.id.clone();
    manager
        .store
        .write(move |tx| {
            shoal_spaces::accesses::records::grant_read(tx, &reader, &tree);
            Ok(())
        })
        .await?;
    let _unrelated = command(&manager, &spaces[1]).await?;
    let ws = &spaces[0];
    let extra = output(ws, 1);
    let plans = plan_reset(&manager, ws).await;
    let run = command(&manager, ws).await?;
    assert_execution_blocks_reset(&manager, plans, &extra).await;
    manager
        .agents
        .finish_execution(&*manager, run.plan.id, ExecutionKind::Command, Some(0))
        .await?;
    let mut plans = plan_reset(&manager, ws).await;
    let report = manager
        .repositories
        .reset_next_output(&*manager, &mut plans, 0, 1 << 30)
        .await
        .expect("planned reset after exit");
    assert!(
        matches!(report.outcome, OutputOutcome::Reset { .. }),
        "{report:?}"
    );
    assert!(!extra.exists(), "{}", extra.display());
    Ok(())
}

/// Record that the runner claimed a CI job in `ws`, whose steps run without
/// an execution of their own.
async fn claim_job(manager: &Manager, ws: &Workspace) -> anyhow::Result<()> {
    let job = serde_json::from_value(serde_json::json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "rust", "labels": ["shoal"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1",
            "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))?;
    let claimed = shoal_runner::jobs::ClaimedJob {
        id: "job".into(),
        repository_id: ws.repository.id.clone(),
        space_id: ws.id.clone(),
        execution_id: None,
        launched_at: None,
        job,
        runner_id: None,
        taken: true,
    };
    let now = crate::time::UnixTime::from_seconds(0);
    let claim = shoal_runner::test_support::Claim::new(claimed, now);
    manager
        .store
        .write(move |tx| shoal_runner::test_support::claimed_job(tx, &claim))
        .await
}

#[tokio::test]
async fn low_disk_keeps_a_running_ci_jobs_outputs_until_the_job_ends() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["ci-rust", "idle"]).await;
    let (job, idle) = (&spaces[0], &spaces[1]);
    claim_job(&manager, job).await?;
    let (built, unused) = (output(job, 2), output(idle, 1));
    let low = manager.config().machine.overload.disk.reset_free_bytes() - 1;
    let mut monitor = Monitor::default();
    let start = Instant::now();
    monitor.check(&manager, start, |_| Ok(low)).await?;
    assert!(!unused.exists(), "{}", unused.display());
    assert!(built.exists(), "{}", built.display());

    let ended = job.id.clone();
    manager
        .store
        .write(move |tx| {
            shoal_runner::jobs::forget_claim_of(tx, &ended);
            Ok(())
        })
        .await?;
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, |_| Ok(low))
        .await?;
    assert!(!built.exists(), "{}", built.display());
    Ok(())
}

#[tokio::test]
async fn a_restore_admitted_after_planning_allows_the_reset() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["restoring"]).await;
    let ws = &spaces[0];
    let _waiting = stopped_agent(&manager, ws, &mut Monitor::default(), Instant::now()).await?;
    let extra = output(ws, 1);
    let mut plans = plan_reset(&manager, ws).await;
    let entries = manager.agents.queue_entries(&*manager).await?;
    let [restore] = entries.as_slice() else {
        panic!("{entries:?}");
    };
    manager
        .agents
        .queue_start(&*manager, restore.id.as_str(), false)
        .await?;
    let report = manager
        .repositories
        .reset_next_output(&*manager, &mut plans, 0, 1 << 30)
        .await
        .expect("planned reset");
    assert!(
        matches!(report.outcome, OutputOutcome::Reset { .. }),
        "{report:?}"
    );
    assert!(!extra.exists(), "{}", extra.display());
    Ok(())
}

#[tokio::test]
async fn disk_cleanup_resets_outputs_before_the_agent_finishes_stopping() -> anyhow::Result<()> {
    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["busy"]).await;
    let ws = &spaces[0];
    let disk = &manager.config().machine.overload.disk;
    let start = Instant::now();
    let mut monitor = Monitor::default();
    let extra = output(ws, 1);
    let _waiting = stopped_agent(&manager, ws, &mut monitor, start).await?;
    assert!(!extra.exists(), "{}", extra.display());
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, |_| {
            Ok(disk.cleanup_free_bytes())
        })
        .await?;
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
    let state = manager.store.state();
    let alerts = shoal_daemon_base::alerts::unread_of(&state, Some(&ws.id));
    let reset = alerts
        .iter()
        .find(|a| a.kind() == AlertKind::OutputsReset)
        .expect("reset alert");
    assert!(!reset.wakes, "{}", reset.message());
    Ok(())
}

#[tokio::test]
async fn a_failed_purge_retries_without_another_eligible_reset() -> anyhow::Result<()> {
    use shoal_repositories::seed::{Layout, state::SeedKey};
    use std::{fs, sync::atomic::Ordering};

    let (root, manager) = manager().await;
    let spaces = seeded_workspaces(&manager, root.path(), &["feature"]).await;
    let ws = &spaces[0];
    let extra = output(ws, 1);
    let layout = Layout::of(&manager.repositories.list()[0], "out");
    let staging = layout.root().join("reset");
    let slot = manager
        .repositories
        .seeds()
        .slot(&SeedKey::new(&ws.repository.id, "out"));
    slot.fail_next_reset_purge.store(true, Ordering::Relaxed);
    let log = root.path().join("disk.log");
    let _capture = shoal_daemon_base::log::capture(fs::File::create(&log)?);
    let mut monitor = Monitor::default();
    let start = Instant::now();
    let disk = &manager.config().machine.overload.disk;
    monitor
        .check(&manager, start, |_| Ok(disk.reset_free_bytes() - 1))
        .await?;

    assert!(!extra.exists(), "{}", extra.display());
    assert!(
        staging.join("old/out/extra").exists(),
        "{}",
        staging.display()
    );
    let message = fs::read_to_string(log)?;
    assert!(
        message.contains("reset the outputs but could not delete"),
        "{message}"
    );
    let alerts = manager.notifications.list(true, 10).await?;
    assert!(
        !alerts.iter().any(|a| a.kind == AlertKind::DiskOutputsReset),
        "{alerts:?}"
    );
    let mut plans = plan_reset(&manager, ws).await;
    let next = manager
        .repositories
        .reset_next_output(&*manager, &mut plans, 0, disk.reset_free_bytes())
        .await;
    assert!(next.is_none(), "{next:?}");

    let marker = ws.path.join("out/keep");
    fs::write(&marker, "live")?;
    let available = |_: &Path| {
        Ok(if staging.exists() {
            0
        } else {
            disk.reset_free_bytes()
        })
    };
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(!staging.exists(), "{}", staging.display());
    assert!(!manager.config_state.disk_space_recovered());
    monitor
        .check(&manager, start + CLEANUP_INTERVAL, available)
        .await?;
    assert!(manager.config_state.disk_space_recovered());
    assert_eq!(fs::read_to_string(marker)?, "live");
    assert!(ws.path.join("out/seed").is_dir(), "{}", ws.path.display());
    assert!(
        layout.root().join("snapshot/outputs/out/seed").is_dir(),
        "{}",
        layout.root().display()
    );
    Ok(())
}
