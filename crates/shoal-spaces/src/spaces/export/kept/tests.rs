use crate::model::Space;
use crate::stand_in::Fixture;

use crate::scope::Caller;
use crate::transfer::{Claim, PackageImport, PackageSource};
use shoal_core::test_support::git;
use shoal_protocol::{
    model::{Head, PreparedBranch, Workspace},
    state::WorkspaceState,
};

fn on_branch(workspace: &Workspace, branch: &str) -> Space {
    let mut workspace = workspace.clone();
    workspace.repository.worktree.head = Head::Branch(branch.into());
    Space::from(workspace)
}

#[tokio::test]
async fn a_renamed_branch_changes_what_a_package_holds() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.coordination.queue = Box::new(crate::stand_in::coordination::queue::Empty);
    })
    .await;
    let workspace = Workspace::new_record(
        "repo".into(),
        "work".into(),
        "/work".into(),
        Head::Branch("one".into()),
        WorkspaceState::Ready,
    );
    let before = manager
        .spaces
        .record_state(&*manager, &on_branch(&workspace, "one"))
        .await;
    let after = manager
        .spaces
        .record_state(&*manager, &on_branch(&workspace, "two"))
        .await;
    assert_ne!(before.unwrap(), after.unwrap());
}

struct TakesOver;

impl crate::daemon::Claims for TakesOver {
    fn claim_moved<'a>(
        &'a self,
        id: &'a shoal_ids::space_ids::SpaceId,
        ticket: &'a shoal_ids::move_tickets::MoveTicket,
    ) -> futures_util::future::BoxFuture<'a, Result<(), crate::daemon::ClaimFailure>> {
        crate::daemon::Claims::claim_moved(&shoal_daemon_base::Absent, id, ticket)
    }

    fn claim_space<'a>(
        &'a self,
        _: &'a shoal_ids::space_ids::SpaceId,
    ) -> futures_util::future::BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn claim_taken_over<'a>(
        &'a self,
        _: &'a shoal_ids::space_ids::SpaceId,
        _: u64,
    ) -> futures_util::future::BoxFuture<'a, Result<(), crate::daemon::ClaimFailure>> {
        Box::pin(async { Ok(()) })
    }

    fn settle_move<'a>(
        &'a self,
        id: &'a shoal_ids::space_ids::SpaceId,
        machine: &'a shoal_ids::member_ids::MemberId,
        ticket: &'a shoal_ids::move_tickets::MoveTicket,
    ) -> futures_util::future::BoxFuture<'a, anyhow::Result<bool>> {
        crate::daemon::Claims::settle_move(&shoal_daemon_base::Absent, id, machine, ticket)
    }

    fn move_kept(&self) -> futures_util::future::BoxFuture<'_, ()> {
        crate::daemon::Claims::move_kept(&shoal_daemon_base::Absent)
    }
}

#[tokio::test]
async fn a_package_of_a_preparing_workspace_carries_its_preparation_which_another_machine_prepares()
{
    let source = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.coordination.queue = Box::new(crate::stand_in::coordination::queue::Empty);
    })
    .await;
    let repo = source.repository("repo").await;
    let new = crate::workspace::NewWorkspace {
        pending: true,
        ..Default::default()
    };
    let creating =
        (source.spaces).create_workspace_with(&*source, &repo.id, "topic".into(), None, new);
    let workspace = creating.await.unwrap();
    let space = source.spaces.space_by_id(&workspace.id).await.unwrap();
    let file = source.root.path().join("space.shoal");

    let exported = (source.spaces)
        .write_kept_package(&*source, &space, file.clone())
        .await
        .unwrap();

    let record = &exported.manifest.space.record;
    assert!(record.worktree.is_none(), "{record:?}");
    let preparation = record.preparing.as_deref().unwrap();
    let carried = (
        preparation.branch.as_str(),
        preparation.from,
        preparation.base.as_deref(),
    );
    assert_eq!(carried, ("topic", PreparedBranch::New, None));

    let destination = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.claims = Box::new(TakesOver);
    })
    .await;
    let there = destination.repository("repo").await;
    let import = PackageImport {
        package: PackageSource::File(file.clone()),
        parent: None,
        repository: Some((&there.id).into()),
        sessions: None,
        claim: Claim::Takeover,
    };
    let input = crate::restore::packages::PackageInput::File(file);
    let imported = (destination.spaces)
        .import_package(&*destination, &import, input, Caller::root())
        .await
        .unwrap();

    let worktree = imported.restored.space.worktree().unwrap();
    assert_eq!(worktree.id, preparation.worktree_id);
    assert_eq!(
        worktree.branch().map(|branch| branch.as_str()),
        Some("topic")
    );
    let head = git(&worktree.path, &["rev-parse", "HEAD"]);
    assert_eq!(head, git(&there.path, &["rev-parse", "main"]));
}

#[tokio::test]
async fn a_preparing_workspace_on_a_local_branch_stays_and_one_on_a_remote_branch_goes() {
    let source = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.coordination.queue = Box::new(crate::stand_in::coordination::queue::Empty);
    })
    .await;
    let repo = source.repository("repo").await;
    let remote = source.root.path().join("remote.git");
    let remote = remote.to_str().unwrap();
    git(&repo.path, &["clone", "--bare", ".", remote]);
    git(&repo.path, &["remote", "add", "origin", remote]);
    git(&repo.path, &["fetch", "origin"]);
    git(&repo.path, &["branch", "feature"]);
    let mut spaces = Vec::new();
    for (name, base) in [("local", "feature"), ("remote", "origin/main")] {
        let new = crate::workspace::NewWorkspace {
            pending: true,
            ..Default::default()
        };
        let base = Some(base.to_owned());
        let creating =
            (source.spaces).create_workspace_with(&*source, &repo.id, name.into(), base, new);
        let workspace = creating.await.unwrap();
        spaces.push(source.spaces.space_by_id(&workspace.id).await.unwrap());
    }

    let carried = (source.spaces)
        .carried_preparations(&*source, &spaces)
        .await;

    assert_eq!(carried.unwrap(), [spaces[1].id.clone()].into());
}

#[tokio::test]
async fn a_moved_preparation_keeps_taking_no_build_outputs() {
    use crate::stand_in::seeds::Recorded;
    let source = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.coordination.queue = Box::new(crate::stand_in::coordination::queue::Empty);
    })
    .await;
    let repo = source.repository("repo").await;
    let new = crate::workspace::NewWorkspace {
        pending: true,
        outputs: crate::config::modes::BuildOutputs::Unused,
        ..Default::default()
    };
    let creating =
        (source.spaces).create_workspace_with(&*source, &repo.id, "read".into(), None, new);
    let workspace = creating.await.unwrap();
    let space = source.spaces.space_by_id(&workspace.id).await.unwrap();
    let file = source.root.path().join("space.shoal");
    let exported = (source.spaces)
        .write_kept_package(&*source, &space, file.clone())
        .await
        .unwrap();
    let preparation = exported.manifest.space.record.preparing.as_deref().unwrap();
    assert!(preparation.without_outputs, "{preparation:?}");
    let recorded = Recorded::default();
    let seeds = recorded.clone();
    let destination = Fixture::supplying(crate::stand_in::CONFIG, move |daemon| {
        daemon.alone();
        daemon.claims = Box::new(TakesOver);
        daemon.seeds = Box::new(seeds.clone());
    })
    .await;
    let there = destination.repository("repo").await;
    let import = PackageImport {
        package: PackageSource::File(file.clone()),
        parent: None,
        repository: Some((&there.id).into()),
        sessions: None,
        claim: Claim::Takeover,
    };
    let input = crate::restore::packages::PackageInput::File(file);

    let imported = (destination.spaces)
        .import_package(&*destination, &import, input, Caller::root())
        .await
        .unwrap();

    let worktree = imported.restored.space.worktree().unwrap();
    assert_eq!(worktree.id, preparation.worktree_id);
    let seeded: Vec<_> = (recorded.starts.lock().unwrap().iter())
        .map(|(worktree, _)| worktree.clone())
        .collect();
    assert!(!seeded.contains(&worktree.id), "{seeded:?}");
}
