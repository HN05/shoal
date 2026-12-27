use super::*;
use crate::daemon::{ClaimFailure, Claims};
use crate::hub_moves::arrivals::Departed;
use crate::removal::UnsavedWork;
use crate::scope::Caller;
use crate::stand_in::Fixture;
use crate::transfer::{
    CarriedRecord, Carrying, Claim, ImportedPackage, PackageImport, PackageSource,
};
use futures_util::future::BoxFuture;
use shoal_core::test_support::git;
use shoal_daemon_base::{
    Absent,
    alerts::{self, AlertKind},
};
use shoal_ids::{member_ids::MemberId, move_tickets::MoveTicket, space_ids::SpaceId};
use shoal_protocol::{
    events::SpaceEvent,
    hub::packages::Departure,
    log::{LogEntry, LogFilter},
    space_names::SpaceSelector,
};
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

    fn claim_taken_over<'a>(
        &'a self,
        _: &'a SpaceId,
        _: u64,
    ) -> BoxFuture<'a, Result<(), ClaimFailure>> {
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

fn commit(worktree: &Path, message: &str) -> String {
    git(worktree, &["commit", "-q", "--allow-empty", "-m", message]);
    git(worktree, &["rev-parse", "HEAD"]).trim().to_owned()
}

async fn taken_over(manager: &Fixture, id: &SpaceId) -> crate::model::RestoredSpace {
    package_taken_over(manager, id).await.restored
}

async fn package_taken_over(manager: &Fixture, id: &SpaceId) -> ImportedPackage {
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
    manager
        .spaces
        .import_package(&**manager, &import, input, Caller::root())
        .await
        .unwrap()
}

fn handed_over_by_laptop() -> Departed {
    Departed {
        machine: "laptop".into(),
        departure: Departure::HandedOver,
    }
}

fn space_moved_alerts(manager: &Fixture, id: &SpaceId) -> Vec<String> {
    let state = manager.store.state();
    alerts::unread_of(&state, Some(id))
        .into_iter()
        .filter(|kept| kept.kind() == AlertKind::SpaceMoved)
        .map(|kept| kept.message().to_owned())
        .collect()
}

async fn logged_moves(manager: &Fixture, id: &SpaceId) -> Vec<String> {
    let entries = manager
        .space_log(&SpaceSelector::id(id), LogFilter::Entries, 50)
        .await
        .unwrap();
    entries
        .into_iter()
        .filter_map(|entry| match entry {
            LogEntry::Event(event) => match event.details.event {
                SpaceEvent::Moved { from } => Some(from),
                _ => None,
            },
            _ => None,
        })
        .collect()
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

#[tokio::test]
async fn an_import_that_takes_a_space_over_returns_with_its_agent_told_once() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.claims = Box::new(TakesOver);
    })
    .await;
    let (workspace, _) = pushed_workspace(&manager).await;
    let ahead = commit(&workspace.path, "pushed after the package");
    git(&workspace.path, &["push", "-q", "origin", "topic"]);
    git(&workspace.path, &["reset", "-q", "--hard", "HEAD~1"]);
    let _expected =
        (manager.spaces.arriving_takeovers).expect(&workspace.id, handed_over_by_laptop());

    taken_over(&manager, &workspace.id).await;

    let told = space_moved_alerts(&manager, &workspace.id);
    let [told] = told.as_slice() else {
        panic!("told {told:?}");
    };
    let continues = format!("continues from its commit {}", &ahead[..7]);
    for said in [
        "Your space moved here from machine laptop",
        "Machine laptop built the package",
        &continues,
    ] {
        assert!(told.contains(said), "{told}");
    }
    assert_eq!(logged_moves(&manager, &workspace.id).await, ["laptop"]);
}

#[tokio::test]
async fn a_chat_a_package_carries_is_told_once_as_it_opens_that_it_continues_from_the_package() {
    let manager = Fixture::supplying(crate::stand_in::CONFIG, |daemon| {
        daemon.alone();
        daemon.claims = Box::new(TakesOver);
    })
    .await;
    let (workspace, packaged) = pushed_workspace(&manager).await;
    let repo = manager
        .find_repository(workspace.repository_id())
        .await
        .unwrap();
    let chat = manager
        .chat("notes", "chat", Some(&repo), Some(&workspace.id))
        .await;
    commit(&workspace.path, "pushed after the package");
    git(&workspace.path, &["push", "-q", "origin", "topic"]);
    git(&workspace.path, &["reset", "-q", "--hard", &packaged]);
    let _expected =
        (manager.spaces.arriving_takeovers).expect(&workspace.id, handed_over_by_laptop());

    let imported = package_taken_over(&manager, &workspace.id).await;
    let [CarriedRecord::Recorded { space, .. }] = imported.carried.as_slice() else {
        panic!("carried {:?}", imported.carried);
    };
    assert_eq!(*space, chat.id);
    let opened = SpaceSelector::id(space);
    (manager.spaces)
        .restore_space(&*manager, &opened, None, Caller::root())
        .await
        .unwrap();

    let told = space_moved_alerts(&manager, &chat.id);
    let [told] = told.as_slice() else {
        panic!("told {told:?}");
    };
    for said in [
        "Your space moved here from machine laptop",
        "Machine laptop built the package",
    ] {
        assert!(told.contains(said), "{told}");
    }
    assert!(!told.contains("as pushed"), "{told}");
}
