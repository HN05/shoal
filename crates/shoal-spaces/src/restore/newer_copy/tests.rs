use super::*;
use crate::daemon::{ClaimFailure, Claims};
use crate::removal::UnsavedWork;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::transfer::{Carrying, Claim, PackageImport, PackageSource};
use futures_util::future::BoxFuture;
use shoal_core::test_support::git;
use shoal_daemon_base::Absent;
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::space_names::SpaceSelector;
use std::path::Path;

#[test]
fn a_takeover_continues_from_the_pushed_branch_only_where_it_holds_commits_the_package_lacks() {
    for unsaved in [false, true] {
        for pushed in [Pushed::Missing, Pushed::Same, Pushed::Behind] {
            assert_eq!(newer(pushed, unsaved), Newer::Package, "{pushed:?}");
        }
        let ahead = newer(Pushed::Ahead, unsaved);
        let keep_package = unsaved;
        assert_eq!(ahead, Newer::PushedBranch { keep_package });
    }
    for unsaved in [false, true] {
        let diverged = newer(Pushed::Diverged, unsaved);
        let keep_package = true;
        assert_eq!(diverged, Newer::PushedBranch { keep_package });
    }
}

/// A hub that takes every takeover.
struct TakesOver;

impl Claims for TakesOver {
    fn claim_moved<'a>(
        &'a self,
        id: &'a SpaceId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Claims::claim_moved(&Absent, id, ticket)
    }

    fn claim_space<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async { Ok(()) })
    }

    fn claim_taken_over<'a>(&'a self, _: &'a SpaceId) -> BoxFuture<'a, Result<(), ClaimFailure>> {
        Box::pin(async { Ok(()) })
    }

    fn settle_move<'a>(
        &'a self,
        id: &'a SpaceId,
        machine: &'a MemberId,
        ticket: &'a MoveTicket,
    ) -> BoxFuture<'a, anyhow::Result<bool>> {
        Claims::settle_move(&Absent, id, machine, ticket)
    }

    fn move_kept(&self) -> BoxFuture<'_, ()> {
        Claims::move_kept(&Absent)
    }
}

/// A workspace on branch `topic` whose repository pushes to an `origin` of
/// its own, with its commit `pushed` there.
async fn pushed_workspace(manager: &Fixture) -> (crate::model::Workspace, String) {
    let repo = manager.repository("repo").await;
    let origin = manager.root.path().join("origin.git");
    let origin = origin.to_str().unwrap();
    git(
        manager.root.path(),
        &["init", "-q", "--bare", "-b", "main", origin],
    );
    git(&repo.path, &["remote", "add", "origin", origin]);
    git(&repo.path, &["push", "-q", "-u", "origin", "main"]);
    let workspace = manager
        .create_workspace(&repo.id, "topic".into(), None, None, None)
        .await
        .unwrap();
    let pushed = commit(&workspace.path, "pushed");
    git(&workspace.path, &["push", "-q", "origin", "topic"]);
    (workspace, pushed)
}

/// Commit an empty change named `message` in `worktree`, returning its ID.
fn commit(worktree: &Path, message: &str) -> String {
    git(worktree, &["commit", "-q", "--allow-empty", "-m", message]);
    git(worktree, &["rev-parse", "HEAD"]).trim().to_owned()
}

/// Move the workspace `id` out into a package, which a takeover then
/// imports here under its ID, as a machine without its branch would.
async fn taken_over(manager: &Fixture, id: &SpaceId) -> crate::model::RestoredSpace {
    let file = manager.root.path().join("space.shoal");
    let selector = SpaceSelector::id(id);
    let moving = manager.move_to_file(
        &selector,
        UnsavedWork::All,
        file.clone(),
        &Carrying::Subtree,
    );
    moving.await.unwrap();
    let repo = manager.root.path().join("repo");
    if !git(&repo, &["branch", "--list", "topic"]).trim().is_empty() {
        git(&repo, &["branch", "-q", "-D", "topic"]);
    }
    let import = PackageImport {
        package: PackageSource::File(file.clone()),
        parent: None,
        repository: None,
        sessions: None,
        claim: Claim::Takeover,
    };
    let input = crate::restore::packages::PackageInput::File(file);
    let imported = manager
        .spaces
        .import_package(&**manager, &import, input, Caller::root())
        .await
        .unwrap();
    imported.restored
}

#[tokio::test]
async fn a_takeover_continues_from_a_pushed_branch_ahead_of_its_package_and_keeps_the_package() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.claims = Box::new(TakesOver);
    })
    .await;
    let (workspace, packaged) = pushed_workspace(&manager).await;
    let ahead = commit(&workspace.path, "pushed after the package");
    git(&workspace.path, &["push", "-q", "origin", "topic"]);
    git(&workspace.path, &["reset", "-q", "--hard", &packaged]);
    std::fs::write(workspace.path.join("unsaved.txt"), "unsaved").unwrap();

    let restored = taken_over(&manager, &workspace.id).await;

    let worktree = restored.space.worktree().unwrap().path.clone();
    assert_eq!(git(&worktree, &["rev-parse", "HEAD"]).trim(), ahead);
    assert!(!worktree.join("unsaved.txt").exists());
    let taken_over = restored.taken_over.unwrap();
    let ContinuedFrom::PushedBranch { commit, kept, .. } = taken_over.from else {
        panic!("continued from {:?}", taken_over.from);
    };
    assert_eq!(commit.as_str(), ahead);
    let selector = SpaceSelector::id(&workspace.id);
    let checkpoints = manager.spaces.checkpoints(&selector, None).await.unwrap();
    let kept = (checkpoints.unwrap().into_iter())
        .find(|checkpoint| Some(checkpoint.number) == kept)
        .unwrap();
    assert_eq!(kept.head.as_str(), packaged);
    assert_ne!(kept.commit, kept.head, "the kept package holds its files");
}

#[tokio::test]
async fn a_takeover_continues_from_a_package_ahead_of_its_pushed_branch() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.claims = Box::new(TakesOver);
    })
    .await;
    let (workspace, _) = pushed_workspace(&manager).await;
    let unpushed = commit(&workspace.path, "unpushed");

    let restored = taken_over(&manager, &workspace.id).await;

    let worktree = restored.space.worktree().unwrap().path.clone();
    assert_eq!(git(&worktree, &["rev-parse", "HEAD"]).trim(), unpushed);
    assert_eq!(restored.taken_over.unwrap().from, ContinuedFrom::Package);
}
