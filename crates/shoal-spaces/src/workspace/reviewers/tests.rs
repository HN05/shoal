use shoal_core::test_support::{commit, git};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_refs::CommitId;
use shoal_store::workspace_records::StoredCheckout;

use super::ReviewerMove;
use crate::model::Access;
use crate::stand_in::Fixture;
use shoal_daemon_base::claims::{ClaimKind, Wanted};

fn head(path: &std::path::Path) -> CommitId {
    CommitId::from(git(path, &["rev-parse", "HEAD"]).trim())
}

#[tokio::test]
async fn a_reviewer_reads_its_worktree_with_a_hold_and_still_moves_to_a_new_head() {
    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let reviewed = head(&repository.path);
    let name = SpaceName::derive("Review", "review");

    let reviewer = (manager.spaces)
        .create_reviewer_workspace(&*manager, &repository.id, SpaceId::root(), &reviewed, name)
        .await
        .unwrap();
    assert!(reviewer.checkout.is_pending(), "{reviewer:?}");
    assert!(!reviewer.path.exists(), "{}", reviewer.path.display());

    let worktree = &reviewer.repository.worktree.id;
    let accesses = crate::accesses::records::accessors(&manager.store.state(), worktree);
    assert!(
        matches!(accesses.as_slice(),
            [access] if access.space == reviewer.id && access.hold && access.access == Access::Read),
        "{accesses:?}"
    );
    // A creation under way holds a move off and keeps its plan.
    let wanted = Wanted::exclusive(ClaimKind::Creation, [worktree]);
    let creation = manager
        .spaces
        .claims
        .try_take(wanted)
        .await
        .unwrap()
        .unwrap();
    assert!(
        manager
            .spaces
            .reviewer_creating(&reviewer.id)
            .await
            .unwrap()
    );
    let held = new_commit(&repository.path, "held");
    let moved = (manager.spaces)
        .move_reviewer_workspace(&*manager, &reviewer.id, &held)
        .await
        .unwrap();
    assert_eq!(moved, ReviewerMove::Creating);
    creation.release().await.unwrap();
    assert!(
        !manager
            .spaces
            .reviewer_creating(&reviewer.id)
            .await
            .unwrap()
    );
    // A move before the worktree exists has it created at the new head.
    let later = new_commit(&repository.path, "later");
    (manager.spaces)
        .move_reviewer_workspace(&*manager, &reviewer.id, &later)
        .await
        .unwrap();
    let selector = SpaceSelector::id(&reviewer.id);
    let created = (manager.spaces)
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    assert_eq!(head(&created.path), later);
    assert_eq!(created.at().map(|at| &at.commit), Some(&later));

    let last = new_commit(&repository.path, "last");
    (manager.spaces)
        .move_reviewer_workspace(&*manager, &reviewer.id, &last)
        .await
        .unwrap();
    assert_eq!(head(&created.path), last);
}

/// A shared `core.worktree` refuses the settings' git profile, which applies
/// once Git has created the worktree.
#[tokio::test]
async fn a_checkout_a_failed_creation_left_moves_to_the_new_head() {
    for recorded in [true, false] {
        let manager = Fixture::with_config(
            "git_profile = 'work'\n[machine.git_profiles.work]\nuser.email = 'work@example.invalid'\n",
        )
        .await;
        let repository = manager.repository("repo").await;
        let checkout = repository.path.to_str().unwrap();
        let reviewed = head(&repository.path);
        let name = SpaceName::derive("Review", "review");
        let reviewer = (manager.spaces)
            .create_reviewer_workspace(&*manager, &repository.id, SpaceId::root(), &reviewed, name)
            .await
            .unwrap();
        let selector = SpaceSelector::id(&reviewer.id);
        let create = || (manager.spaces).create_pending_worktree(&*manager, &selector, None);
        git(&repository.path, &["config", "core.worktree", checkout]);
        let failed = create().await.unwrap_err();
        git(&repository.path, &["config", "--unset", "core.worktree"]);
        assert_eq!(head(&reviewer.path), reviewed, "{failed:#}");
        if !recorded {
            forget_git_dir(&manager, &reviewer.id).await;
        }

        let later = new_commit(&repository.path, "later");
        let moved = (manager.spaces)
            .move_reviewer_workspace(&*manager, &reviewer.id, &later)
            .await
            .unwrap();
        assert_eq!(moved, ReviewerMove::Moved);
        let created = create().await.unwrap();

        assert_eq!(head(&created.path), later, "recorded: {recorded}");
        assert!(created.path.join("later").exists());
        assert_eq!(created.at().map(|at| &at.commit), Some(&later));
    }
}

/// As a crash between Git's add and the record of it leaves the workspace.
async fn forget_git_dir(manager: &Fixture, id: &SpaceId) {
    let id = id.clone();
    (manager.store)
        .write(move |tx| {
            crate::spaces::records::update_workspace(tx, &id, |row| {
                row.checkout = StoredCheckout::Pending {
                    base: None,
                    git_dir: None,
                };
            });
            Ok(())
        })
        .await
        .unwrap();
}

fn new_commit(path: &std::path::Path, name: &str) -> CommitId {
    std::fs::write(path.join(name), format!("{name}\n")).unwrap();
    commit(path, name);
    head(path)
}

#[tokio::test]
async fn a_reviewer_takes_no_seed_where_a_workspace_at_its_commit_does() {
    use crate::stand_in::{Supplied, seeds::Recorded};
    use crate::workspace::NewWorkspace;
    let recorded = Recorded::default();
    let seeds = recorded.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        Supplied::alone(supplied);
        supplied.seeds = Box::new(seeds.clone());
    })
    .await;
    let repository = manager.repository("repo").await;
    let reviewed = head(&repository.path);
    let name = SpaceName::derive("Review", "review");

    let reviewer = (manager.spaces)
        .create_reviewer_workspace(&*manager, &repository.id, SpaceId::root(), &reviewed, name)
        .await
        .unwrap();
    let state = manager.store.state();
    let waits = crate::workspace::awaits_seeded_worktree(&state, &reviewer.id).unwrap();
    assert!(!waits, "a pending reviewer waits for no seed build");
    let selector = SpaceSelector::id(&reviewer.id);
    let reviewer = (manager.spaces)
        .create_pending_worktree(&*manager, &selector, None)
        .await
        .unwrap();
    let start = crate::protocol::CommitStart::Revision(Some(reviewed.to_string()));
    let at_commit = (manager.spaces)
        .create_at_commit_start(
            &*manager,
            repository.id.clone().into(),
            start,
            NewWorkspace::default(),
        )
        .await
        .unwrap();

    let seeded: Vec<_> = (recorded.starts.lock().unwrap().iter())
        .map(|(worktree, _)| worktree.clone())
        .collect();
    assert_eq!(seeded, [at_commit.repository.worktree.id]);
    assert_eq!(head(&reviewer.path), reviewed);
}

#[tokio::test]
async fn a_review_waits_only_for_a_bounded_time_before_recording_the_reviewer() {
    use shoal_daemon_base::slow_record::SlowRecord;

    let manager = Fixture::new().await;
    let repository = manager.repository("repo").await;
    let reviewed = head(&repository.path);
    let record = SlowRecord::default();
    let held = record
        .pass("seed build", manager.gates.lock_git(&repository.id))
        .await;
    let request = || {
        manager.spaces.create_reviewer_workspace(
            &*manager,
            &repository.id,
            SpaceId::root(),
            &reviewed,
            SpaceName::derive("Review", "review"),
        )
    };
    tokio::time::pause();
    let error = request().await.unwrap_err();
    tokio::time::resume();
    let message = error.to_string();
    assert!(
        message.contains("Git gate held by pass seed build"),
        "{message}"
    );
    assert!(manager.spaces.list_workspaces().await.unwrap().is_empty());
    drop(held);
    let reviewer = request().await.unwrap();
    assert!(reviewer.checkout.is_pending());
}
