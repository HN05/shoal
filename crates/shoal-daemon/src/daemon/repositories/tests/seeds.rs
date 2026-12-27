use shoal_core::test_support::stalls::{HANG_LIMIT, HangGuard, guard};
use std::{fs, path::Path, time::Duration};

use shoal_repositories::seed::{Layout, Snapshot};

use crate::daemon::claims::ClaimKind;
use crate::daemon::test_support::seeds::{NO_PRESSURE, SEED, admitting, seeded};
use crate::daemon::test_support::{
    commit, git, install_test_script, manager, native_cloning, repository,
};
use crate::daemon::{Manager, notifications::AlertKind};
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::state::WorkspaceState;
use shoal_protocol::space_names::SpaceSelector;

fn modified(path: &Path) -> std::time::SystemTime {
    fs::metadata(path).unwrap().modified().unwrap()
}

/// Builds wait under host pressure; tests choose the pressure they see.
async fn configure(manager: &Manager, text: &str) {
    crate::daemon::test_support::configure(manager, text).await;
}

/// Wait until no task space remains, as once a seed build's admission
/// dropped its space, whose removal runs on its own task.
async fn task_spaces_gone(manager: &Manager) {
    let limit = HangGuard::start(HANG_LIMIT);
    loop {
        let spaces = manager.spaces.chats().await.unwrap();
        if spaces.iter().all(|space| space.task().is_none()) {
            return;
        }
        assert!(!limit.expired(), "task spaces stayed: {spaces:?}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Without native cloning a seed build fails at its clone and is reported,
/// never copied.
async fn assert_clone_refused(manager: &Manager, layout: &Layout) {
    assert!(Snapshot::open(layout).unwrap().is_none());
    let notifications = manager.notifications.list(true, 10).await.unwrap();
    assert!(
        notifications
            .iter()
            .any(|notification| notification.kind == AlertKind::SeedFailed),
        "{notifications:?}"
    );
}

#[tokio::test]
async fn new_workspaces_start_from_the_default_branch_build() {
    let (temp, manager) = manager().await;
    configure(&manager, NO_PRESSURE).await;
    let checkout = repository(temp.path(), "repo");
    // The build edits a tracked file, which must not lend its time.
    let script = checkout.join("seed.sh");
    install_test_script(
        &script,
        "#!/bin/sh\ntouch \"$GOCACHE/seed\" || exit 1\nmkdir -p out\ncat other > out/built\necho edit >> tracked\n",
    );
    fs::write(
        checkout.join(".shoal.toml"),
        format!("{SEED}[env]\nGOCACHE = '{{cache.go}}'\n[caches.go]\n"),
    )
    .unwrap();
    fs::write(checkout.join("other"), "first\n").unwrap();
    for file in ["seed.sh", ".shoal.toml", "other"] {
        commit(&checkout, file);
    }
    let repo = manager
        .repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let _admitting = admitting(&manager);
    manager.repositories.refresh_seeds(&*manager).await;
    // The build prepared and used the shared cache.
    let cache = repo.workspaces_dir.join(".caches/shared/go");
    assert!(cache.join("seed").exists());
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&manager, &layout).await;
    }
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    let built = git(&checkout, &["rev-parse", "main"]);
    assert_eq!(snapshot.commit, built.trim());
    // The build's task space goes once it ends, leaving the snapshot.
    task_spaces_gone(&manager).await;
    assert!(Snapshot::open(&layout).unwrap().is_some());

    fs::write(checkout.join("other"), "second\n").unwrap();
    commit(&checkout, "other");
    let workspace = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await
        .unwrap();
    assert_eq!(
        fs::read_to_string(workspace.path.join("out/built")).unwrap(),
        "first\n"
    );
    let seed = layout.worktree();
    assert_eq!(
        modified(&workspace.path.join("seed.sh")),
        modified(&seed.join("seed.sh"))
    );
    for changed in ["other", "tracked"] {
        assert_ne!(
            modified(&workspace.path.join(changed)),
            modified(&seed.join(changed)),
            "{changed}"
        );
    }

    // The moved default branch rebuilds the seed, restoring the edited file.
    manager.repositories.refresh_seeds(&*manager).await;
    let snapshot = Snapshot::open(&layout).unwrap().unwrap();
    assert_eq!(
        snapshot.commit,
        git(&checkout, &["rev-parse", "main"]).trim()
    );
    assert_eq!(
        fs::read_to_string(seed.join("tracked")).unwrap(),
        "initial\nedit\n"
    );
    // Shoal's own seed worktree is never listed as untracked.
    let untracked = manager.spaces.untracked_worktrees(&*manager).await.unwrap();
    assert!(untracked.is_empty(), "{untracked:?}");

    manager
        .repositories
        .remove(
            &*manager,
            &repo.id,
            shoal_repositories::ForeignWorktrees::Refuse,
        )
        .await
        .unwrap();
    assert!(!layout.root().exists());
}

#[tokio::test]
async fn a_command_is_admitted_while_a_seed_waits_for_git() {
    use shoal_agents::queue::state::{Measured, MeasuredKind, Serving};
    use shoal_protocol::runs::CommandKey;
    use std::sync::Arc;

    let (temp, manager) = manager().await;
    configure(&manager, NO_PRESSURE).await;
    let (_, repo) = seeded(&manager, temp.path(), "#!/bin/sh\nexit 0\n").await;
    let other = repository(temp.path(), "other");
    let other = manager
        .repositories
        .register(other.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&other.id, "work".into(), None, None, None)
        .await
        .unwrap();
    let git = manager.gates.lock_git(&repo.id).await;
    let gate = manager.gates.git_gate(&repo.id);
    let holders = Arc::strong_count(&gate);
    let _admitting = admitting(&manager);
    let unrelated = async {
        guard("the seed waiting for Git", async {
            while Arc::strong_count(&gate) == holders {
                tokio::task::yield_now().await;
            }
        })
        .await;
        let queue = manager.agents.agent_queue();
        assert!(
            queue.running_oneshots().is_empty(),
            "the blocked seed reserved memory"
        );
        let serving = Serving {
            space: workspace.id.clone(),
            queued_after: 0,
        };
        let measured = Measured {
            kind: MeasuredKind::Command(CommandKey::Named("test".into())),
            estimate: None,
            per_job: None,
            needs: Default::default(),
            exclusive: Vec::new(),
        };
        let mut command = queue.request_measured(&other.id, Some(serving), measured, false, |_| {});
        guard("command admission while Git is held", command.admitted()).await;
        let running = queue.running_oneshots();
        assert_eq!(running.len(), 1);
        assert_eq!(running[0].id, command.id());
        assert!(
            Arc::strong_count(&gate) > holders,
            "the seed stopped waiting"
        );
        drop(command);
        drop(git);
    };
    tokio::join!(manager.repositories.refresh_seeds(&*manager), unrelated);
    assert!(Layout::of(&repo, "out").log().exists());
}

#[tokio::test]
async fn a_start_releases_the_git_gate_before_its_seed_step() {
    let (temp, manager) = manager().await;
    configure(&manager, NO_PRESSURE).await;
    let (_, repo) = seeded(&manager, temp.path(), "#!/bin/sh\nmkdir -p out\n").await;
    // A swap holds the snapshot, so the start's seed step waits.
    let key = shoal_repositories::seed::state::SeedKey::new(&repo.id, "out");
    let slot = manager.repositories.seeds().slot(&key);
    let swap = slot.write_snapshot().await;
    let creating = tokio::spawn({
        let manager = manager.clone();
        let id = repo.id.clone();
        async move { (manager.create_workspace(&id, "feature".into(), None, None, None)).await }
    });
    // Creation records the workspace under the Git gate.
    let id = guard("the creation's workspace record", async {
        loop {
            if let Some(workspace) = manager.spaces.list_workspaces().await.unwrap().pop() {
                return workspace.id;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
    })
    .await;
    let git = guard(
        "the Git gate, which creation releases before its seed step",
        manager.gates.lock_git(&repo.id),
    )
    .await;
    drop(git);
    let workspace = manager.spaces.workspace_by_id(&id).await.unwrap();
    assert_eq!(workspace.state, WorkspaceState::Preparing);
    let claimed = (manager.claims).is_claimed(
        ClaimKind::Creation,
        workspace.repository.worktree.id.as_str(),
    );
    assert!(
        claimed.await.unwrap(),
        "creation claims the workspace it seeds"
    );
    drop(swap);
    let workspace = creating.await.unwrap().unwrap();
    assert_eq!(workspace.state, WorkspaceState::Ready);
    let claimed = (manager.claims).is_claimed(
        ClaimKind::Creation,
        workspace.repository.worktree.id.as_str(),
    );
    assert!(!claimed.await.unwrap(), "creation releases its claim");
}

#[tokio::test]
async fn a_copy_s_starting_checkpoint_holds_the_seed_it_started_with() {
    let (temp, manager) = manager().await;
    configure(&manager, NO_PRESSURE).await;
    // The output is not ignored, so a checkpoint keeps it.
    let (_, repo) = seeded(
        &manager,
        temp.path(),
        "#!/bin/sh\nmkdir -p out\necho built > out/built\n",
    )
    .await;
    let source = manager
        .create_workspace(&repo.id, "source".into(), None, None, None)
        .await
        .unwrap();
    // Taken before the first build, so it holds no output.
    let checkpoint = manager
        .spaces
        .take_checkpoint(&*manager, &SpaceSelector::id(&source.id), None)
        .await
        .unwrap();
    let _admitting = admitting(&manager);
    manager.repositories.refresh_seeds(&*manager).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&manager, &layout).await;
    }
    let request = crate::protocol::CopySource {
        workspace: SpaceSelector::id(&source.id),
        checkpoint: Some(checkpoint.number),
    };
    let copy = manager
        .spaces
        .create_copy(
            &*manager,
            (&repo.id).into(),
            &request,
            None,
            Default::default(),
        )
        .await
        .unwrap();
    assert!(copy.path.join("out/built").is_file());
    assert!(
        shoal_spaces::inspection::holds_starting_files(&copy)
            .await
            .unwrap()
    );
}

#[tokio::test]
async fn a_named_reset_replaces_the_output_and_records_the_measured_bytes() -> anyhow::Result<()> {
    use shoal_daemon_base::callers::Caller;
    use shoal_protocol::{
        cleanup::OutputOutcome,
        events::{EventItem, SpaceEvent},
        model::EventCause,
    };
    use shoal_repositories::seed::reset::{OutputMode, OutputRequest};
    let (temp, manager) = manager().await;
    if !native_cloning(temp.path()) {
        return Ok(());
    }
    configure(&manager, NO_PRESSURE).await;
    let (_, repo) = seeded(
        &manager,
        temp.path(),
        "#!/bin/sh\nmkdir -p out\necho built >out/app\n",
    )
    .await;
    let _admission = admitting(&manager);
    manager.repositories.refresh_seeds(&*manager).await;
    let ws = manager
        .create_workspace(&repo.id, "feature".into(), None, None, None)
        .await?;
    let out = ws.path.join("out");
    fs::write(out.join("extra"), vec![1u8; 8192])?;
    fs::write(ws.path.join("seed.sh"), "edited")?;
    fs::File::open(ws.path.join("seed.sh"))?.set_modified(std::time::UNIX_EPOCH)?;
    let mut target = crate::model::Space::from(ws.clone());
    target.agent = Some("codex".parse()?);
    let reset = async |mode: OutputMode<'_>| {
        let request = OutputRequest {
            spaces: vec![target.clone()],
            repositories: std::slice::from_ref(&repo),
            caller: Caller::root(),
            named: true,
            mode,
        };
        manager
            .repositories
            .cleanup_outputs(&*manager, request)
            .await
    };
    let lifecycle = || shoal_store::lifecycle::lifecycle(&manager.store.state(), &ws.id).unwrap();
    let before = lifecycle().generation;
    let mut targets = Default::default();
    let preview = reset(OutputMode::Preview(&mut targets)).await;
    assert_eq!(lifecycle().generation, before);
    let OutputOutcome::Reset { bytes } = preview[0].outcome else {
        panic!("{preview:?}")
    };
    assert!(out.join("extra").exists());
    let mut changed = targets.clone();
    changed.get_mut(&ws.id).unwrap()[0]
        .outputs
        .push("new".into());
    let refused = reset(OutputMode::Confirmed(&changed)).await;
    assert!(
        matches!(refused[0].outcome, OutputOutcome::Failed(_)),
        "{refused:?}"
    );
    assert!(out.join("extra").exists());
    assert_eq!(lifecycle().generation, before);
    let result = reset(OutputMode::Confirmed(&targets)).await;
    let released = lifecycle();
    assert_ne!(released.generation, before);
    assert_eq!(released.state, shoal_protocol::state::WorkspaceState::Ready);
    assert!(
        matches!(result[0].outcome, OutputOutcome::Reset { bytes: returned } if returned == bytes),
        "{result:?}"
    );
    assert_eq!(fs::read_to_string(out.join("app"))?, "built\n");
    assert!(!out.join("extra").exists());
    assert!(modified(&ws.path.join("seed.sh")) > modified(&out.join("app")));
    let events = manager.space_events(None, 100).await?;
    let logged = events.iter().any(|entry| {
        let EventItem::Event(item) = entry else { return false; };
        item.details.space_id == ws.id
            && item.details.cause == Some(EventCause::Requested)
            && matches!(item.details.event, SpaceEvent::OutputsReset { bytes: returned } if returned == bytes)
            && shoal_protocol::log::LogEntry::Event(item.clone()).is_entry()
    });
    assert!(logged, "{events:?}");
    let state = manager.store.state();
    let alerts = shoal_daemon_base::alerts::unread_of(&state, Some(&ws.id));
    let reset = alerts
        .iter()
        .find(|alert| alert.kind() == AlertKind::OutputsReset)
        .expect("output reset alert");
    assert!(!reset.wakes, "{}", reset.message());
    Ok(())
}

#[tokio::test]
async fn a_restored_unsaved_edit_is_newer_than_the_seed_s_outputs() {
    let (temp, manager) = manager().await;
    configure(&manager, NO_PRESSURE).await;
    let script = "#!/bin/sh\nmkdir -p out\ncat tracked > out/built\n";
    let (checkout, repo) = seeded(&manager, temp.path(), script).await;
    // Ignored, so the checkpoint leaves the output to the seed.
    fs::write(checkout.join(".gitignore"), "out/\n").unwrap();
    commit(&checkout, ".gitignore");
    let _admitting = admitting(&manager);
    manager.repositories.refresh_seeds(&*manager).await;
    let layout = Layout::of(&repo, "out");
    if !native_cloning(layout.root()) {
        return assert_clone_refused(&manager, &layout).await;
    }
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    fs::write(workspace.path.join("tracked"), "edited\n").unwrap();
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::IncludeDirectoryProcesses,
        )
        .await
        .unwrap();

    let restored = manager
        .restore_workspace(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let path = &restored.space.worktree().unwrap().path;
    assert_eq!(
        fs::read_to_string(path.join("out/built")).unwrap(),
        "initial\n"
    );
    assert_eq!(
        fs::read_to_string(path.join("tracked")).unwrap(),
        "edited\n"
    );
    assert!(modified(&path.join("tracked")) > modified(&path.join("out/built")));
}
