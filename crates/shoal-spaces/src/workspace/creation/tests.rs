use crate::model::Workspace;
use crate::stand_in::Fixture;
use crate::state::WorkspaceState;
use crate::workspace::creation::*;

use shoal_protocol::space_names::SpaceSelector;
use std::fs;

/// The one workspace `manager` records.
async fn only_workspace(manager: &Fixture) -> Workspace {
    let workspaces = manager.spaces.list_workspaces().await.unwrap();
    let [workspace] = workspaces.as_slice() else {
        panic!("{workspaces:?}");
    };
    workspace.clone()
}
#[tokio::test]
async fn existing_base_falls_back_only_when_the_default_ref_is_missing() {
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = crate::stand_in::repository(root.path(), "repo");
    // The cached remote HEAD names the default branch without reading it.
    crate::stand_in::git(&path, &["switch", "-c", "topic"]);
    crate::stand_in::git(&path, &["remote", "add", "origin", "/missing"]);
    crate::stand_in::git(
        &path,
        &[
            "symbolic-ref",
            "refs/remotes/origin/HEAD",
            "refs/remotes/origin/main",
        ],
    );
    let topic = crate::stand_in::git(&path, &["rev-parse", "topic"]);
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    assert_eq!(
        existing_base(&repo, &"topic".into()).await.unwrap(),
        "refs/heads/main"
    );
    let main = path.join(".git/refs/heads/main");
    fs::write(&main, "garbage\n").unwrap();
    assert!(existing_base(&repo, &"topic".into()).await.is_err());
    fs::remove_file(&main).unwrap();
    assert_eq!(
        existing_base(&repo, &"topic".into()).await.unwrap(),
        topic.trim()
    );
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_creation_that_fails_after_its_branch_stays_retryable() {
    use crate::stand_in::{block_worktrees, git, repository};
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let blocked = block_worktrees(&path);
    let failed = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await;
    assert!(failed.is_err(), "{failed:?}");
    let workspace = only_workspace(&manager).await;
    assert_eq!(workspace.state, WorkspaceState::Failed);
    assert!(workspace.checkout.is_pending());
    assert!(
        !manager
            .spaces
            .claims
            .is_claimed(
                shoal_daemon_base::claims::ClaimKind::Creation,
                workspace.id.as_str(),
            )
            .await
            .unwrap()
    );
    // The branch Git created before the worktree failed is the one a retry
    // checks out.
    assert!(!git(&path, &["branch", "--list", "topic"]).trim().is_empty());
    drop(blocked);
    let selector = SpaceSelector::id(&workspace.id);
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    assert!(!created.checkout.is_pending());
    let branch = git(&created.path, &["branch", "--show-current"]);
    assert_eq!(branch.trim(), "topic");
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_failed_outside_copy_is_retried_from_its_source() {
    use crate::stand_in::{block_worktrees, git, repository};
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let source = root.path().join("outside");
    git(
        &path,
        &["worktree", "add", "-b", "outside", source.to_str().unwrap()],
    );
    let source = fs::canonicalize(source).unwrap();
    fs::write(source.join("unsaved"), "copied").unwrap();
    let blocked = block_worktrees(&path);
    let failed = manager
        .spaces
        .adopt_workspace(&*manager, &repo.id, &source, true)
        .await;
    assert!(failed.is_err(), "{failed:?}");
    drop(blocked);
    let workspace = (manager.spaces.list_workspaces().await.unwrap().into_iter())
        .find(|workspace| workspace.path != source)
        .unwrap();
    assert!(workspace.checkout.is_pending());
    let selector = SpaceSelector::id(&workspace.id);
    // A retry while the source is gone names it.
    let moved = root.path().join("moved");
    fs::rename(&source, &moved).unwrap();
    let gone = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap_err();
    assert!(format!("{gone:#}").contains("is gone"), "{gone:#}");
    fs::rename(&moved, &source).unwrap();
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    assert_eq!(created.state, WorkspaceState::Ready);
    let copied = fs::read_to_string(created.path.join("unsaved")).unwrap();
    assert_eq!(copied, "copied");
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_retried_outside_copy_keeps_what_the_earlier_try_left() {
    use crate::stand_in::{git, repository};
    use std::os::unix::fs::PermissionsExt;
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let source = root.path().join("outside");
    git(
        &path,
        &["worktree", "add", "-b", "outside", source.to_str().unwrap()],
    );
    let source = fs::canonicalize(source).unwrap();
    // A file it cannot read fails the copy once Git created the worktree.
    let unreadable = source.join("unreadable");
    fs::write(&unreadable, "secret").unwrap();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
    let failed = manager
        .spaces
        .adopt_workspace(&*manager, &repo.id, &source, true)
        .await;
    assert!(failed.is_err(), "{failed:?}");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644)).unwrap();
    let workspace = (manager.spaces.list_workspaces().await.unwrap().into_iter())
        .find(|workspace| workspace.path != source)
        .unwrap();
    assert!(workspace.checkout.git_dir().is_some(), "{workspace:?}");
    fs::write(workspace.path.join("edited"), "by hand").unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    let checkpoints = manager
        .spaces
        .checkpoints(&selector, None)
        .await
        .unwrap()
        .unwrap();
    let kept = checkpoints.iter().any(|checkpoint| {
        git(&path, &["show", &format!("{}:edited", checkpoint.commit)]) == "by hand"
    });
    assert!(kept, "{checkpoints:?}");
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_retried_copy_refuses_the_branch_an_earlier_try_made_where_the_source_was() {
    use crate::stand_in::{block_worktrees, commit, git, repository};
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let source = root.path().join("outside");
    git(
        &path,
        &["worktree", "add", "-b", "outside", source.to_str().unwrap()],
    );
    let source = fs::canonicalize(source).unwrap();
    let blocked = block_worktrees(&path);
    let failed = manager
        .spaces
        .adopt_workspace(&*manager, &repo.id, &source, true)
        .await;
    assert!(failed.is_err(), "{failed:?}");
    drop(blocked);
    let workspace = (manager.spaces.list_workspaces().await.unwrap().into_iter())
        .find(|workspace| workspace.path != source)
        .unwrap();
    let branch = workspace.branch().unwrap().to_string();
    // The source moves on past the commit the earlier try made the branch at.
    fs::write(source.join("later"), "later").unwrap();
    commit(&source, "later");
    let selector = SpaceSelector::id(&workspace.id);
    let refused = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap_err();
    assert!(format!("{refused:#}").contains(&branch), "{refused:#}");
    git(&path, &["branch", "-D", &branch]);
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    let head = git(&created.path, &["rev-parse", "HEAD"]);
    assert_eq!(head, git(&source, &["rev-parse", "HEAD"]));
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_retried_outside_copy_refuses_a_source_that_moved_past_its_worktree() {
    use crate::stand_in::{commit, git, repository};
    use std::os::unix::fs::PermissionsExt;
    let manager = Fixture::new().await;
    let root = &manager.root;
    let path = repository(root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let source = root.path().join("outside");
    git(
        &path,
        &["worktree", "add", "-b", "outside", source.to_str().unwrap()],
    );
    let source = fs::canonicalize(source).unwrap();
    // A file it cannot read fails the copy once Git created the worktree.
    let unreadable = source.join("unreadable");
    fs::write(&unreadable, "secret").unwrap();
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o000)).unwrap();
    let failed = manager
        .spaces
        .adopt_workspace(&*manager, &repo.id, &source, true)
        .await;
    assert!(failed.is_err(), "{failed:?}");
    fs::set_permissions(&unreadable, fs::Permissions::from_mode(0o644)).unwrap();
    fs::write(source.join("later"), "later").unwrap();
    commit(&source, "later");
    let workspace = (manager.spaces.list_workspaces().await.unwrap().into_iter())
        .find(|workspace| workspace.path != source)
        .unwrap();
    let selector = SpaceSelector::id(&workspace.id);
    let refused = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(!workspace.path.join("later").exists());
    manager.store.shutdown().await;
}

#[tokio::test]
async fn a_creation_that_ends_leaves_a_workspace_a_removal_took() {
    let manager = Fixture::new().await;
    let path = crate::stand_in::repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(path.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let workspace = manager
        .create_workspace(&repo.id, "taken".into(), None, None, None)
        .await
        .unwrap();
    for state in [WorkspaceState::Preparing, WorkspaceState::Removing] {
        (manager.spaces.set_state(&workspace.id, state, None))
            .await
            .unwrap();
    }
    let finished = manager.spaces.finish_materialization(&workspace, false);
    let error = finished.await.unwrap_err();
    assert!(error.to_string().contains("removing"), "{error:#}");
    let failed = manager
        .spaces
        .fail_preparation(&workspace.id, "add failed".into());
    failed.await.unwrap();
    let taken = manager.spaces.workspace_by_id(&workspace.id).await.unwrap();
    assert_eq!(
        (taken.state, taken.error.clone()),
        (WorkspaceState::Removing, None)
    );
}

#[tokio::test]
async fn a_new_workspace_takes_no_id_a_space_has_or_had() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let live = (manager.create_workspace(&repo.id, "live".into(), None, None, None))
        .await
        .unwrap();
    let removed = (manager.create_workspace(&repo.id, "gone".into(), None, None, None))
        .await
        .unwrap();
    (manager.spaces.remove_selected(
        &*manager,
        &SpaceSelector::id(&removed.id),
        crate::removal::UnsavedWork::All,
        crate::removal::InspectionPolicy::GitOnly,
    ))
    .await
    .unwrap();

    for taken in [&live.id, &removed.id] {
        let error = manager.spaces.refuse_taken_id(taken).await.unwrap_err();
        assert!(error.to_string().contains("already"), "{error}");
    }
    let fresh = shoal_ids::space_ids::SpaceId::generate();
    manager.spaces.refuse_taken_id(&fresh).await.unwrap();
}

#[tokio::test]
async fn creation_claims_cover_seeding_and_release_on_cancellation() -> anyhow::Result<()> {
    use crate::stand_in::{Supplied, seeds::Paused};
    use shoal_daemon_base::claims::ClaimKind;
    let paused = Paused::default();
    let seeds = paused.clone();
    let fixture = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let path = crate::stand_in::repository(fixture.root.path(), "repo");
    let repo = fixture
        .register_repository(path.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let manager = fixture.daemon.clone();
    let repository = repo.id.clone();
    let creating = tokio::spawn(async move {
        manager
            .create_workspace(&repository, "topic".into(), None, None, None)
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        paused.entered.notified(),
    )
    .await?;
    let workspace = only_workspace(&fixture).await;
    assert!(
        fixture
            .spaces
            .claims
            .is_claimed(
                ClaimKind::Creation,
                workspace.repository.worktree.id.as_str()
            )
            .await?
    );
    let _git = fixture
        .spaces
        .gates
        .try_lock_git(&repo.id)
        .context("seeding releases the Git gate")?;
    creating.abort();
    let cancelled = creating.await;
    assert!(
        cancelled.as_ref().is_err_and(|error| error.is_cancelled()),
        "{cancelled:?}"
    );
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        fixture
            .spaces
            .claims
            .wait_for_creation(&workspace.repository.worktree.id),
    )
    .await??;
    assert!(
        fixture
            .spaces
            .workspace_by_id(&workspace.id)
            .await?
            .checkout
            .is_pending()
    );
    fixture.store.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn manual_removal_waits_through_seeding() -> anyhow::Result<()> {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    use crate::stand_in::{Supplied, seeds::Paused};
    let paused = Paused::default();
    let seeds = paused.clone();
    let fixture = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let path = crate::stand_in::repository(fixture.root.path(), "repo");
    let repo = fixture
        .register_repository(path.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let manager = fixture.daemon.clone();
    let repository = repo.id.clone();
    let creating = tokio::spawn(async move {
        manager
            .create_workspace(&repository, "topic".into(), None, None, None)
            .await
    });
    tokio::time::timeout(
        std::time::Duration::from_secs(60),
        paused.entered.notified(),
    )
    .await?;
    let workspace = only_workspace(&fixture).await;
    let selector = SpaceSelector::id(&workspace.id);
    let reserving = fixture.spaces.remove_selected(
        &*fixture,
        &selector,
        UnsavedWork::All,
        InspectionPolicy::GitOnly,
    );
    tokio::pin!(reserving);
    tokio::select! {
        result = &mut reserving => anyhow::bail!("removal reserved a seeding workspace: {result:?}"),
        _ = fixture.spaces.claims.refused.notified() => {}
    }
    // The removal asked to end the seed wait before it waited.
    assert_eq!(
        *paused.stopped.lock().unwrap(),
        std::slice::from_ref(&workspace.id)
    );
    paused.finish.notify_one();
    let created = creating.await??;
    assert_eq!(created.state, WorkspaceState::Ready);
    assert!(reserving.await?.removed);
    assert!(!workspace.path.exists());
    fixture.store.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn a_space_holds_a_new_worktree_without_working_there() {
    let manager = Fixture::new().await;
    let checkout = shoal_core::test_support::repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await
        .unwrap();
    let holder = manager
        .create_workspace(&repo.id, "holder".into(), None, None, None)
        .await
        .unwrap();
    // The holder's access is recorded with the worktree, before Git runs.
    let read = crate::model::Access::Read;
    let new = NewWorkspace {
        held_by: Some(crate::workspace::Holder {
            space: holder.id.clone(),
            access: read,
            builds_on: Some(crate::forge::numbers::PullNumber::new(7)),
        }),
        ..Default::default()
    };

    let held = (manager.spaces)
        .create_workspace_with(&*manager, &repo.id, "held".into(), None, new)
        .await
        .unwrap();

    let worktree = &held.repository.worktree.id;
    assert_ne!(worktree, &holder.repository.worktree.id);
    assert!(held.path.exists());
    let state = manager.store.state();
    let own = shoal_store::spaces::worktree_of(&state, &holder.id);
    assert_eq!(own.as_ref(), Some(&holder.repository.worktree.id));
    let accessors = crate::accesses::records::accessors(&state, worktree);
    assert!(
        matches!(accessors.as_slice(),
            [access] if access.space == holder.id && access.hold && access.access == read),
        "{accessors:?}"
    );
    let row = shoal_store::spaces::worktree_row(&state, worktree).unwrap();
    assert_eq!(row.state, WorkspaceState::Ready);
    assert_eq!(
        row.builds_on,
        Some(crate::forge::numbers::PullNumber::new(7))
    );
}
