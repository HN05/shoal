use crate::git;
use crate::model::Workspace;
use crate::stand_in::Fixture;
use crate::workspace::ownership::*;
use anyhow::Result;
use anyhow::ensure;
use rustix::fs::{Mode, OFlags, open};
use rustix::io::Errno;
use shoal_core::test_support::{make_fifo, repository};
use shoal_daemon_base::ownership::marked_owner;
use shoal_protocol::space_names::SpaceSelector;
use std::fs;
use std::path::Path;
use std::path::PathBuf;

use crate::state::WorkspaceState;
use shoal_daemon_base::ownership::OWNER_MARKER;

fn workspace() -> Workspace {
    Workspace::new_record(
        "repository".into(),
        "workspace".into(),
        PathBuf::from("/workspace"),
        crate::model::Head::Branch("branch".into()),
        WorkspaceState::Ready,
    )
}

/// Open the FIFO at `path` for writing, which ends a wait to open it for
/// reading; fails with `ENXIO` instead of waiting when no reader waits.
fn open_writer(path: &Path) -> rustix::io::Result<fs::File> {
    let flags = OFlags::WRONLY | OFlags::NONBLOCK | OFlags::CLOEXEC;
    Ok(open(path, flags, Mode::empty())?.into())
}

/// A workspace on branch `name` of a new repository whose creation, as a
/// restart cut it short, left the worktree Git created without recording or
/// marking its admin directory: failed, with its pending worktree.
async fn cut_short(name: &str) -> Result<(Fixture, Workspace)> {
    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, name.into(), None, None, None)
        .await?;
    fs::remove_file(git::git_dir(&workspace.path).await?.join(OWNER_MARKER))?;
    let id = workspace.id.clone();
    manager
        .store
        .write(move |db| {
            shoal_store::test_support::lifecycles::put_workspace(db, &id, WorkspaceState::Failed)?;
            let state = db.state();
            let workspace = shoal_store::spaces::workspace_row(&state, &id);
            let base = workspace.and_then(|workspace| workspace.base().cloned());
            crate::workspace::creation::pending::rows::cut_short(db, &id, base)
        })
        .await?;
    let workspace = manager.spaces.workspace_by_id(&workspace.id).await?;
    Ok((manager, workspace))
}
#[test]
fn a_marker_or_a_recorded_path_claims_an_admin_directory() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let git_dir = temp.path().join("admin");
    fs::create_dir(&git_dir)?;
    let different = temp.path().join("different");
    fs::create_dir(&different)?;
    let mut other = workspace();
    other.checkout = crate::model::Checkout::Pending {
        base: None,
        git_dir: Some(temp.path().join("admin/../admin")),
    };
    assert!(claims_git_dir(&other, &git_dir, None));
    assert!(!claims_git_dir(&other, &different, None));
    assert!(claims_git_dir(
        &other,
        &different,
        Some(other.repository.worktree.id.as_str())
    ));
    // A marker an earlier release wrote names the space (#5715).
    assert!(claims_git_dir(&other, &different, Some(other.id.as_str())));
    assert!(!claims_git_dir(&other, &different, Some("another")));
    Ok(())
}

#[tokio::test]
async fn a_marker_read_that_waits_in_open_leaves_the_runtime_thread_free() -> Result<()> {
    use std::{
        io::Write,
        sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        },
        time::Duration,
    };

    let manager = Fixture::new().await;
    let temp = &manager.root;
    let checkout = repository(temp.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "stalled".into(), None, None, None)
        .await?;
    // Opening a FIFO for reading waits for a writer, as opening a file waits
    // on a volume whose file access stalls.
    let marker = git::git_dir(&workspace.path).await?.join(OWNER_MARKER);
    fs::remove_file(&marker)?;
    make_fifo(&marker);
    // A read on the test's one runtime thread would keep this task from ever
    // writing the marker; the hang guard ends that read so the test fails.
    let guarded = Arc::new(AtomicBool::new(false));
    std::thread::spawn({
        let (guarded, marker) = (guarded.clone(), marker.clone());
        move || {
            std::thread::sleep(Duration::from_secs(60));
            guarded.store(true, Ordering::SeqCst);
            let _ = open_writer(&marker);
        }
    });

    let verified = tokio::spawn({
        let (manager, workspace) = (manager.daemon.clone(), workspace.clone());
        async move { manager.spaces.verify_worktree(&*manager, &workspace).await }
    });
    // Opening the writer succeeds only once the read waits in open, so this
    // runs on the runtime thread while the read waits.
    let mut writer = loop {
        ensure!(
            !guarded.load(Ordering::SeqCst),
            "the marker read held the runtime thread"
        );
        match open_writer(&marker) {
            Ok(writer) => break writer,
            Err(Errno::NXIO) => {
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            Err(error) => return Err(error.into()),
        }
    };
    writeln!(writer, "{}", workspace.repository.worktree.id)?;
    drop(writer);

    verified.await??;
    Ok(())
}

#[tokio::test]
async fn a_retried_creation_records_the_admin_directory_a_cut_short_one_left() -> Result<()> {
    let (manager, workspace) = cut_short("topic").await?;
    assert!(workspace.checkout.unborn());
    // A worktree whose creation is pending was never ready to be moved.
    assert_eq!(manager.spaces.missing_worktree(&workspace).await?, None);
    let selector = SpaceSelector::id(&workspace.id);
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await?;
    assert_eq!(created.state, WorkspaceState::Ready);
    let admin_dir = git::git_dir(&created.path).await?;
    assert_eq!(created.checkout.git_dir(), Some(admin_dir.as_path()));
    assert_eq!(
        marked_owner(&admin_dir)?.as_deref(),
        Some(created.repository.worktree.id.as_str())
    );
    Ok(())
}

#[tokio::test]
async fn removal_takes_the_worktree_a_cut_short_creation_left() -> Result<()> {
    use crate::removal::{InspectionPolicy, UnsavedWork};
    let (manager, workspace) = cut_short("topic").await?;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await?;
    assert!(!workspace.path.exists());
    assert!(
        manager
            .spaces
            .find_space(&workspace.id)
            .await?
            .and_then(|space| space.into_workspace().ok())
            .is_none()
    );
    Ok(())
}

#[tokio::test]
async fn a_retried_creation_adds_again_what_a_cut_short_add_left() -> Result<()> {
    let (manager, workspace) = cut_short("topic").await?;
    // Git keeps an add's admin directory locked until its checkout ends.
    let repo = manager.find_repository(workspace.repository_id()).await?;
    crate::stand_in::git(
        &repo.path,
        &["worktree", "lock", workspace.path.to_str().unwrap()],
    );
    fs::write(workspace.path.join("edited"), "by hand")?;
    let common_dir = CommonDir::of(&repo.path);
    let recovered = manager
        .spaces
        .recover_git_dir(&workspace, &common_dir)
        .await?;
    assert!(recovered.checkout.unborn());
    // Files there may be someone's work, which a retry keeps.
    let selector = SpaceSelector::id(&workspace.id);
    let refused = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await;
    assert!(refused.is_err(), "{refused:?}");
    assert!(workspace.path.join("edited").exists());
    // Once only the `.git` link the add wrote is left, it adds it again.
    for entry in fs::read_dir(&workspace.path)? {
        let entry = entry?;
        match entry.file_name() == ".git" {
            true => {}
            false if entry.file_type()?.is_dir() => fs::remove_dir_all(entry.path())?,
            false => fs::remove_file(entry.path())?,
        }
    }
    let created = manager
        .spaces
        .create_pending_worktree(&*manager, &selector, None)
        .await?;
    assert_eq!(created.state, WorkspaceState::Ready);
    assert!(!created.path.join("edited").exists());
    let admin_dir = git::git_dir(&created.path).await?;
    assert!(!admin_dir.join("locked").exists());
    Ok(())
}

#[tokio::test]
async fn startup_remarks_a_marker_naming_the_space_with_the_worktree() -> Result<()> {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "remarked".into(), None, None, None)
        .await?;
    let worktree = workspace.repository.worktree.id.as_str();
    assert_ne!(workspace.id.as_str(), worktree);
    let admin_dir = git::git_dir(&workspace.path).await?;
    fs::write(admin_dir.join(OWNER_MARKER), format!("{}\n", workspace.id))?;

    manager.spaces.mark_worktrees_by_their_ids().await?;
    assert_eq!(marked_owner(&admin_dir)?.as_deref(), Some(worktree));
    Ok(())
}

#[tokio::test]
async fn verifying_a_worktree_remarks_a_marker_naming_the_space() -> Result<()> {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "moved".into(), None, None, None)
        .await?;
    let admin_dir = git::git_dir(&workspace.path).await?;
    fs::write(admin_dir.join(OWNER_MARKER), format!("{}\n", workspace.id))?;

    (manager.spaces)
        .verify_worktree(&*manager.daemon, &workspace)
        .await?;
    let worktree = workspace.repository.worktree.id.as_str();
    assert_eq!(marked_owner(&admin_dir)?.as_deref(), Some(worktree));
    Ok(())
}

#[tokio::test]
async fn verifying_a_worktree_leaves_a_marker_that_names_it_alone() -> Result<()> {
    use std::os::unix::fs::MetadataExt;
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    // A migrated worktree keeps its space's ID, so its marker names both.
    let id = shoal_ids::space_ids::SpaceId::generate();
    let new = crate::workspace::NewWorkspace {
        id: Some(id.clone()),
        worktree: Some(id.as_str().into()),
        ..Default::default()
    };
    let workspace = (manager.spaces)
        .create_workspace_with(&*manager.daemon, &repo.id, "settled".into(), None, new)
        .await?;
    assert_eq!(
        workspace.id.as_str(),
        workspace.repository.worktree.id.as_str()
    );
    let marker = git::git_dir(&workspace.path).await?.join(OWNER_MARKER);
    let before = fs::metadata(&marker)?.ino();

    (manager.spaces)
        .verify_worktree(&*manager.daemon, &workspace)
        .await?;
    assert_eq!(fs::metadata(&marker)?.ino(), before);
    Ok(())
}

#[tokio::test]
async fn a_moved_worktree_whose_marker_names_its_space_is_still_its_own() -> Result<()> {
    let manager = Fixture::new().await;
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = manager
        .create_workspace(&repo.id, "moved".into(), None, None, None)
        .await?;
    let admin_dir = git::git_dir(&workspace.path).await?;
    fs::write(admin_dir.join(OWNER_MARKER), format!("{}\n", workspace.id))?;
    let moved = manager.root.path().join("moved-away");
    let status = std::process::Command::new("git")
        .arg("-C")
        .arg(&checkout)
        .args(["worktree", "move"])
        .arg(&workspace.path)
        .arg(&moved)
        .status()?;
    ensure!(status.success(), "git worktree move failed");

    let found = manager.spaces.missing_worktree(&workspace).await?;
    assert!(found.is_some(), "{found:?}");
    let worktree = workspace.repository.worktree.id.as_str();
    assert_eq!(marked_owner(&admin_dir)?.as_deref(), Some(worktree));
    Ok(())
}
