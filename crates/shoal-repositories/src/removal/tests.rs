use anyhow::{Context, Result};
use shoal_core::test_support::{git, repository};
use shoal_daemon_base::ownership::paths::real_directory_identity;
use std::fs;
use std::path::PathBuf;

use shoal_protocol::model::Repository;

use super::{ForeignWorktrees, RemovalRun, verify_directory};
use crate::stand_in::{self, Fixture};

#[tokio::test]
async fn removal_refuses_a_checkout_whose_config_sets_bare() -> Result<()> {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (root, repositories) = (&fixture.root, &fixture.repositories);
    let checkout = repository(root.path(), "repo");
    let repo = repositories
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    git(&repo.path, &["config", "core.bare", "true"]);

    assert!(
        repositories
            .remove(&*fixture.daemon, &repo.id, ForeignWorktrees::Refuse)
            .await
            .is_err()
    );
    assert!(repo.path.exists());

    git(&repo.path, &["config", "core.bare", "false"]);
    repositories
        .remove(&*fixture.daemon, &repo.id, ForeignWorktrees::Refuse)
        .await?;
    assert!(!repo.path.exists());
    Ok(())
}

/// One worktree an agent tool made inside it, with a change of its own, and
/// one beside it, locked.
async fn checkout_with_worktrees_outside_shoal(
    fixture: &Fixture,
) -> Result<(Repository, Vec<PathBuf>)> {
    let checkout = repository(fixture.root.path(), "repo");
    let repo = (fixture.repositories)
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let inside = repo.path.join(".claude/worktrees/agent");
    let beside = fixture.root.path().join("beside");
    for (path, branch) in [(&inside, "agent"), (&beside, "beside")] {
        git(
            &repo.path,
            &["worktree", "add", "-b", branch, path.to_str().unwrap()],
        );
    }
    fs::write(inside.join("tracked"), "changed\n")?;
    git(&repo.path, &["worktree", "lock", beside.to_str().unwrap()]);
    let beside = fs::canonicalize(beside)?;
    Ok((repo, vec![fs::canonicalize(inside)?, beside]))
}

#[tokio::test]
async fn a_removal_names_every_worktree_outside_shoal_it_refuses() -> Result<()> {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (repo, outside) = checkout_with_worktrees_outside_shoal(&fixture).await?;
    let repositories = &fixture.repositories;
    // Git lists worktrees in its admin directory's order, which the file
    // system decides.
    let mut listed = repositories.worktrees_outside_shoal(&repo).await?;
    listed.sort();
    let mut expected = outside.clone();
    expected.sort();
    assert_eq!(listed, expected);

    let refused = repositories.remove(&*fixture.daemon, &repo.id, ForeignWorktrees::Refuse);
    let error = format!("{:#}", refused.await.unwrap_err());
    for path in &outside {
        assert!(error.contains(path.to_str().unwrap()), "{error}");
        assert!(path.exists());
    }
    assert!(repo.path.exists());
    assert_eq!(repositories.list().len(), 1);
    Ok(())
}

#[tokio::test]
async fn a_forced_removal_deletes_the_worktrees_outside_shoal_with_the_checkout() -> Result<()> {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (repo, outside) = checkout_with_worktrees_outside_shoal(&fixture).await?;
    let repositories = &fixture.repositories;

    (repositories.remove(&*fixture.daemon, &repo.id, ForeignWorktrees::Delete)).await?;
    for path in &outside {
        assert!(!path.exists(), "{}", path.display());
    }
    assert!(!repo.path.exists());
    assert!(repositories.list().is_empty());
    Ok(())
}

#[tokio::test]
async fn a_checkout_git_cannot_read_lists_no_worktrees_outside_shoal() -> Result<()> {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (repo, _) = checkout_with_worktrees_outside_shoal(&fixture).await?;
    fs::rename(repo.path.join(".git"), repo.path.join("git"))?;

    let listed = fixture.repositories.worktrees_outside_shoal(&repo).await?;
    assert_eq!(listed, Vec::<PathBuf>::new());
    Ok(())
}

#[test]
fn recorded_identity_verifies_and_refuses_a_replaced_directory() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let root = fs::canonicalize(temp.path())?;
    let directory = root.join("checkout");
    fs::create_dir(&directory)?;
    let current = real_directory_identity(&directory)?.context("missing identity")?;
    verify_directory(&directory, Some(&current), false)?;
    assert!(verify_directory(&directory, None, true).is_err());

    let moved = root.join("moved");
    fs::rename(&directory, &moved)?;
    fs::create_dir(&directory)?;
    assert!(verify_directory(&directory, Some(&current), true).is_err());
    fs::remove_dir(&directory)?;
    verify_directory(&directory, Some(&current), true)?;
    verify_directory(&directory, None, false)?;
    assert!(verify_directory(&directory, Some(&current), false).is_err());
    Ok(())
}

#[tokio::test]
async fn removal_refuses_a_checkout_holding_another_repositorys_directory() {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (root, repositories) = (&fixture.root, &fixture.repositories);
    let checkout = repository(root.path(), "project");
    let elsewhere = repository(root.path(), "elsewhere");
    let other = repositories
        .register(elsewhere.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    // An earlier root_dir placed the other repository's directory here.
    let reserved = std::fs::canonicalize(&checkout)
        .unwrap()
        .join(".shoal")
        .join("elsewhere");
    std::fs::create_dir_all(reserved.join(".shoal")).unwrap();
    let (id, directory) = (other.id.clone(), reserved.clone());
    repositories
        .store
        .write(move |tx| {
            let mut repository = crate::records::one(&tx.state(), &id)?;
            repository.workspaces_dir = directory;
            crate::records::write(tx, &repository)
        })
        .await
        .unwrap();
    let project = repositories
        .register(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    assert!(
        repositories
            .remove(&*fixture.daemon, &project.id, ForeignWorktrees::Refuse)
            .await
            .is_err()
    );
    assert!(reserved.join(".shoal").exists());
}

#[tokio::test]
async fn removal_refuses_a_repository_inside_its_local_config_directory() {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let root = fixture.root.path();
    let parent = fixture.register(repository(root, "parent").display()).await;
    let repositories = &fixture.repositories;
    let local = repositories.local_config_path(&parent.id).await.unwrap();
    let directory = local.parent().unwrap();
    fs::create_dir_all(directory).unwrap();
    // Registration refuses this place; an earlier version recorded it.
    let registered = fixture.register(repository(root, "nested").display()).await;
    let nested = directory.join("nested");
    fs::rename(&registered.path, &nested).unwrap();
    let (id, path) = (registered.id, nested.clone());
    let moved = repositories.store.write(move |tx| {
        let mut repository = crate::records::one(&tx.state(), &id)?;
        repository.path = path;
        crate::records::write(tx, &repository)
    });
    moved.await.unwrap();

    assert!(
        repositories
            .remove(&*fixture.daemon, &parent.id, ForeignWorktrees::Refuse)
            .await
            .is_err()
    );
    assert!(nested.exists());
}

#[tokio::test]
async fn a_removal_a_stopped_daemon_left_finishes_when_it_resumes() -> Result<()> {
    let fixture = Fixture::supplying(stand_in::unused).await;
    let (root, repositories) = (&fixture.root, &fixture.repositories);
    let checkout = repository(root.path(), "repo");
    let repo = repositories
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let identity = real_directory_identity(&repo.path)?;
    let registry = repositories.claims.registry().await?;
    let handovers = repositories.claims.handovers([]).await?;
    let run = RemovalRun {
        registry: &registry,
        handovers: handovers.authority(),
        unattended: false,
        foreign_worktrees: ForeignWorktrees::Refuse,
    };
    (repositories.record_removal(&repo.id, identity.as_deref(), &[], run)).await?;
    drop(registry);

    repositories.resume_removals(&*fixture.daemon).await;
    assert!(!repo.path.exists());
    assert!(repositories.list().is_empty());
    Ok(())
}

pub(crate) fn workspace_paths() -> Vec<Vec<PathBuf>> {
    vec![
        vec![PathBuf::from("/work/fix"), PathBuf::from("/work/docs")],
        Vec::new(),
    ]
}

#[tokio::test]
async fn repository_removal_ends_the_creating_workspaces_seed_wait() -> Result<()> {
    use shoal_core::test_support::stalls::guard;
    use shoal_daemon_base::claims::{ClaimKind, Wanted};

    let fixture = Fixture::new().await;
    let repositories = &fixture.repositories;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = repositories
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = fixture.record_workspace(&repo, "waiting", None).await;
    let creation = repositories
        .claims
        .take(Wanted::exclusive(
            ClaimKind::Creation,
            [&workspace.repository.worktree.id],
        ))
        .await?;
    let preparing = repositories.seeds().preparing(&workspace.id);
    let removing = repositories.lock_for_removal((&repo.id).into());
    tokio::pin!(removing);
    tokio::select! {
        _ = &mut removing => anyhow::bail!("removal passed active creation"),
        () = guard("the creation to stop waiting for a seed", preparing.stopped()) => {}
    }
    drop(preparing);
    creation.release().await?;
    let _locked = guard("repository removal after creation", removing).await?;
    Ok(())
}

#[tokio::test]
async fn a_removal_claims_the_hand_over_of_a_child_created_while_it_waited() -> Result<()> {
    use shoal_core::test_support::stalls::guard;
    use shoal_ids::space_ids::SpaceId;
    use shoal_protocol::test_support::workspace;
    use shoal_store::test_support::seeds;

    let fixture = Fixture::supplying(stand_in::unused).await;
    let repositories = &fixture.repositories;
    let checkout = repository(fixture.root.path(), "repo");
    let repo = repositories
        .register(checkout.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let worktree = fixture.root.path().join("fix");
    let parent = workspace("parent", repo.id.as_str(), "fix", &worktree);
    let (parent_id, late) = (parent.id.clone(), SpaceId::from("late"));
    (repositories.store)
        .write(move |tx| seeds::workspace(tx, &parent).map(drop))
        .await?;
    let held = repositories.gates.lock_git(&repo.id).await;
    let gate = repositories.gates.git_gate(&repo.id);
    let queued = std::sync::Arc::strong_count(&gate);

    let locking = repositories.lock_for_removal((&repo.id).into());
    tokio::pin!(locking);
    let at_git = async {
        while std::sync::Arc::strong_count(&gate) == queued {
            tokio::task::yield_now().await;
        }
    };
    tokio::select! {
        _ = &mut locking => anyhow::bail!("the removal passed the held Git gate"),
        () = guard("the removal at the Git gate", at_git) => {}
    }
    let (child, above) = (late.clone(), parent_id.clone());
    (repositories.store)
        .write(move |tx| {
            seeds::bare_space(tx, &child)?;
            seeds::parent(tx, &child, &above)
        })
        .await?;
    drop(held);

    let (_, removal) = guard("the removal's locks", locking).await?;
    let authority = removal.handovers.authority();
    let state = repositories.store.state();
    assert!(authority.covers(&state, &parent_id));
    assert!(authority.covers(&state, &late));
    Ok(())
}
