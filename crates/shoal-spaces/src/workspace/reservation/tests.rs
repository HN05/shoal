use super::*;
use crate::stand_in::Fixture;
use anyhow::Context;
use shoal_daemon_base::claims::Wanted;

#[tokio::test]
async fn active_creation_refuses_lifecycle_reservations() -> Result<()> {
    let fixture = Fixture::new().await;
    let repo = fixture.repository("repo").await;
    let workspace = fixture
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await?;
    let claim = fixture
        .spaces
        .claims
        .try_take(Wanted::exclusive(
            ClaimKind::Creation,
            [&workspace.repository.worktree.id],
        ))
        .await?
        .context("creation was unclaimed")?;
    let rules = RemovalRules {
        awaiting_setup: true,
        ..Default::default()
    };
    for state in [
        WorkspaceState::Ready,
        WorkspaceState::Failed,
        WorkspaceState::Preparing,
    ] {
        fixture.spaces.set_state(&workspace.id, state, None).await?;
        let refused = fixture
            .spaces
            .reserve_lifecycle_for_removal(&workspace, rules)
            .await;
        let error = refused
            .err()
            .context("a reservation passed the active creation")?
            .to_string();
        assert!(error.contains("being created"), "{error}");
        assert_eq!(
            fixture.spaces.workspace_by_id(&workspace.id).await?.state,
            state
        );
    }
    claim.release().await?;
    let reservation = fixture
        .spaces
        .reserve_lifecycle_for_removal(&workspace, rules)
        .await?;
    fixture.spaces.release_lifecycle(reservation, None).await?;
    fixture.store.shutdown().await;
    Ok(())
}

#[tokio::test]
async fn reservation_waits_follow_only_their_workspace_through_release_or_removal() -> Result<()> {
    use shoal_store::test_support::{seeds, watches::poll_pending};
    use std::cell::Cell;

    let fixture = Fixture::new().await;
    let repo = fixture.repository("repo").await;
    let first = fixture
        .create_workspace(&repo.id, "one".into(), None, None, None)
        .await?;
    let second = fixture
        .create_workspace(&repo.id, "two".into(), None, None, None)
        .await?;
    let spaces = &fixture.spaces;
    for id in [&first.id, &second.id] {
        spaces.set_state(id, WorkspaceState::Updating, None).await?;
    }
    let one = &first.repository.worktree.id;
    let two = &second.repository.worktree.id;
    let before = spaces.lifecycle_generation(one).await?;
    let checks = Cell::new(0);
    let mut released = std::pin::pin!(spaces.await_reservation_end(one, || {
        checks.set(checks.get() + 1);
        Ok(())
    }));
    let mut removed = std::pin::pin!(spaces.await_reservation_end(two, || Ok(())));
    let ready = poll_pending(released.as_mut());
    let gone = poll_pending(removed.as_mut());

    spaces
        .set_state(&first.id, WorkspaceState::Ready, None)
        .await?;
    assert_eq!((ready.count(), gone.count()), (1, 0));
    let after = released.await?;
    assert_ne!(before, after);
    assert_eq!(after, spaces.lifecycle_generation(one).await?);
    assert_eq!(checks.get(), 2);

    let lost = second.id.clone();
    fixture
        .store
        .write(move |tx| seeds::forget_space(tx, &lost))
        .await?;
    assert_eq!(gone.count(), 1);
    let error = removed.await.unwrap_err();
    assert!(error.to_string().contains("no longer exists"), "{error:#}");
    Ok(())
}

#[test]
fn a_held_worktree_takes_no_lifecycle_operation_while_its_repository_moves() -> Result<()> {
    use shoal_store::repositories::RepositoryState;
    use shoal_store::test_support::{lifecycles::kept, migrated_with, seeds, write};

    let mut db = migrated_with(crate::migrations::TESTED)?;
    let tx = write(&mut db)?;
    let holder = seeds::ready_workspace(&tx, "home", "holder", "topic")?;
    let held = seeds::ready_workspace(&tx, "repo", "held", "second")?;
    crate::spaces::records::work_in(&tx, &held.id, None);
    seeds::repository_standing(&tx, &"repo".into(), RepositoryState::Moving)?;
    let removing = WorkspaceState::Removing;
    let reserve = |worktree| {
        hold(
            &tx,
            &holder.id,
            Some(worktree),
            removing,
            Default::default(),
            kept(),
        )
    };

    let refused = reserve(&held.repository.worktree.id)
        .err()
        .context("reserved")?;
    assert!(
        refused.to_string().contains("repository move"),
        "{refused:#}"
    );
    let _own = reserve(&holder.repository.worktree.id)?;
    Ok(())
}
