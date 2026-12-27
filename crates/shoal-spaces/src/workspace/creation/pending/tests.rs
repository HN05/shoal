use super::*;

#[test]
fn a_worktree_takes_the_seed_unless_it_copies_a_live_or_outside_worktree() {
    let takes = |source: PendingSource| source.takes_seed();
    let new = PendingSource::New {
        base: None,
        files: None,
    };
    assert!(takes(new));
    let removed_copy = PendingSource::Copy {
        workspace: "source".into(),
        checkpoint: Some(CheckpointNumber::from(3)),
    };
    assert!(
        takes(removed_copy),
        "a checkpoint's files start from the seed"
    );
    let restore = PendingSource::Restore {
        checkpoint: CheckpointNumber::from(3),
        base: None,
    };
    assert!(takes(restore));
    let live_copy = PendingSource::Copy {
        workspace: "source".into(),
        checkpoint: None,
    };
    assert!(!takes(live_copy), "a live copy takes its source's files");
    let outside = PendingSource::Outside {
        path: "/elsewhere".into(),
    };
    assert!(!takes(outside));
}

#[test]
fn a_pending_worktree_names_the_revision_it_starts_from_the_seed_at() {
    let new = |base| PendingSource::New { base, files: None };
    let head: CommitId = "abc123".into();
    let cases = [
        (new(None), Some(SeededRevision::DefaultBranch)),
        (
            new(Some(PendingBase::Ref("release".into()))),
            Some(SeededRevision::Named("release".into())),
        ),
        // A stacked branch's base is read only at its creation.
        (new(Some(PendingBase::Space("below".into()))), None),
        (
            PendingSource::Commit {
                head: head.clone(),
                files: None,
            },
            Some(SeededRevision::Named(head.to_string())),
        ),
        (
            PendingSource::Moved { head: head.clone() },
            Some(SeededRevision::Named(head.to_string())),
        ),
        (
            PendingSource::Restore {
                checkpoint: CheckpointNumber::from(3),
                base: None,
            },
            None,
        ),
        (
            PendingSource::Copy {
                workspace: "source".into(),
                checkpoint: None,
            },
            None,
        ),
        (
            PendingSource::Outside {
                path: "/elsewhere".into(),
            },
            None,
        ),
    ];
    for (source, expected) in cases {
        let shown = format!("{source:?}");
        assert_eq!(source.seeded_revision(), expected, "{shown}");
    }
}

#[test]
fn a_worktree_without_build_outputs_neither_takes_nor_waits_for_the_seed() {
    let head: CommitId = "abc123".into();
    let plans = |outputs| {
        let new = WorkspaceSource::New { base: None };
        [
            PendingWorktree::commit((head.clone(), None), None, (None, outputs)),
            PendingWorktree::of((new, None, None), Some("work"), (None, outputs)),
            PendingWorktree::copy(("source".into(), Some(3.into())), None, (None, outputs)),
        ]
    };
    let [commit, new, copy] = plans(BuildOutputs::Seeded);
    assert!([&commit, &new, &copy].iter().all(|plan| plan.takes_seed()));
    assert_eq!(
        commit.seeded_revision(),
        Some(SeededRevision::Named(head.to_string()))
    );
    assert_eq!(new.seeded_revision(), Some(SeededRevision::DefaultBranch));
    for plan in plans(BuildOutputs::Unused) {
        assert!(!plan.takes_seed(), "{plan:?}");
        assert_eq!(plan.clone().seeded_revision(), None, "{plan:?}");
    }
}

#[tokio::test]
async fn a_pending_attempt_claims_its_transition_and_excludes_a_competitor() -> Result<()> {
    use crate::stand_in::{Fixture, repository};
    use crate::workspace::NewWorkspace;
    use shoal_daemon_base::claims::records;
    let fixture = Fixture::new().await;
    let path = repository(fixture.root.path(), "repo");
    let repo = fixture
        .register_repository(path.to_string_lossy().into_owned().into(), None, None)
        .await?;
    let workspace = fixture
        .spaces
        .create_workspace_with(
            &*fixture,
            &repo.id,
            "topic".into(),
            None,
            NewWorkspace {
                pending: true,
                ..Default::default()
            },
        )
        .await?;
    assert!(!records::held(
        &fixture.store.state(),
        ClaimKind::Creation,
        workspace.repository.worktree.id.as_str()
    ));
    fixture
        .spaces
        .set_state(
            &workspace.id,
            WorkspaceState::Failed,
            Some("interrupted".into()),
        )
        .await?;
    let attempt = fixture.spaces.claim_pending_worktree(&workspace).await?;
    let snapshot = fixture.store.state();
    let state = shoal_store::lifecycle::lifecycle(&snapshot, &workspace.id)
        .context("the worktree has a lifecycle")?;
    assert_eq!(state.state, WorkspaceState::Preparing);
    assert!(records::held(
        &snapshot,
        ClaimKind::Creation,
        workspace.repository.worktree.id.as_str()
    ));
    let plan = rows::read(&snapshot, &workspace.id)?;
    let competing = fixture.spaces.claim_pending_worktree(&workspace).await;
    assert!(competing.is_err(), "a competing attempt must be refused");
    assert_eq!(rows::read(&fixture.store.state(), &workspace.id)?, plan);
    let claim = attempt
        .creation
        .context("the pending attempt claims creation")?;
    claim.release().await?;
    let retry = fixture.spaces.claim_pending_worktree(&workspace).await?;
    let interrupted = retry.creation.context("a retry claims creation")?;
    std::mem::forget(interrupted);
    let fixture = fixture.reopen().await;
    fixture.spaces.claims.release_earlier_runs().await?;
    assert!(!records::held(
        &fixture.store.state(),
        ClaimKind::Creation,
        workspace.repository.worktree.id.as_str()
    ));
    let created = fixture
        .spaces
        .create_pending_worktree(&*fixture, &SpaceSelector::id(&workspace.id), None)
        .await?;
    assert!(!created.checkout.is_pending());
    fixture.store.shutdown().await;
    Ok(())
}
