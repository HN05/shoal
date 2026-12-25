use crate::lifecycle::Removal;
use crate::model::{Access, Workspace, WorktreeHold};
use crate::notifications::AlertKind;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_protocol::removal::WorktreeGoes;
use shoal_protocol::space_names::SpaceSelector;

async fn workspaces(manager: &Fixture) -> (Workspace, Workspace) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create =
        |name: &'static str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    (create("fix").await.unwrap(), create("docs").await.unwrap())
}

async fn remove(manager: &Fixture, workspace: &Workspace) {
    let unsaved = UnsavedWork::default();
    let removal = Removal::Manual {
        unsaved: &unsaved,
        inspection: InspectionPolicy::GitOnly,
        release_holds: true,
        taking: None,
        for_repository: false,
        moved: None,
        lives_on: false,
    };
    let selector = SpaceSelector::id(&workspace.id);
    (manager.spaces.remove(&**manager, &selector, removal))
        .await
        .unwrap();
}

fn held(reason: &str) -> Option<WorktreeHold> {
    Some(WorktreeHold {
        reason: Some(reason.into()),
    })
}

#[tokio::test]
async fn a_space_holds_another_worktree_with_its_reason_and_changes_it() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    let given = (manager.spaces)
        .set_worktree_access(
            &*manager,
            &docs.id,
            worktree,
            Access::Read,
            held("reviews it"),
        )
        .await
        .unwrap();
    assert_eq!(given.accessor.hold, held("reviews it"));
    let changed = (manager.spaces)
        .set_worktree_access(&*manager, &docs.id, worktree, Access::Write, None)
        .await
        .unwrap();
    let accessor = changed.accessor;
    assert_eq!((accessor.access, accessor.hold), (Access::Write, None));
    let listed = manager.spaces.listed_worktrees();
    let fix_listed = (listed.iter())
        .find(|listed| listed.worktree.id == *worktree)
        .unwrap();
    let names: Vec<(&str, bool)> = (fix_listed.accessors.iter())
        .map(|accessor| (accessor.name.as_str(), accessor.works_there))
        .collect();
    assert_eq!(names, [("fix", true), ("docs", false)]);
}

#[tokio::test]
async fn a_release_leaves_the_worktree_to_the_space_that_works_there() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    (manager.spaces)
        .set_worktree_access(
            &*manager,
            &docs.id,
            worktree,
            Access::Write,
            held("keeps it"),
        )
        .await
        .unwrap();
    let goes = manager
        .spaces
        .release_worktree(&*manager, &docs.id, worktree);
    assert_eq!(goes.await.unwrap(), None);
    let again = manager
        .spaces
        .release_worktree(&*manager, &docs.id, worktree);
    let error = again.await.unwrap_err();
    assert!(error.to_string().contains("no access"), "{error}");
}

#[tokio::test]
async fn the_space_working_in_a_worktree_keeps_its_access_and_hold() {
    let manager = Fixture::new().await;
    let (fix, _docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    let release = manager
        .spaces
        .release_worktree(&*manager, &fix.id, worktree);
    let error = release.await.unwrap_err();
    assert!(error.to_string().contains("works in"), "{error}");
    let dropped = (manager.spaces)
        .set_worktree_access(&*manager, &fix.id, worktree, Access::Write, None)
        .await
        .unwrap_err();
    assert!(dropped.to_string().contains("keeps its hold"), "{dropped}");
    let read = (manager.spaces)
        .set_worktree_access(&*manager, &fix.id, worktree, Access::Read, held("reads"))
        .await
        .unwrap_err();
    assert!(read.to_string().contains("keeps write access"), "{read}");
}

#[tokio::test]
async fn the_last_holders_release_removes_the_worktree_and_tells_its_readers() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    (manager.spaces)
        .set_worktree_access(
            &*manager,
            &docs.id,
            worktree,
            Access::Write,
            held("keeps it"),
        )
        .await
        .unwrap();
    let reader = manager.chat("talk", "chat", None, None).await;
    (manager.spaces)
        .set_worktree_access(&*manager, &reader.id, worktree, Access::Read, None)
        .await
        .unwrap();
    remove(&manager, &fix).await;

    let goes = manager
        .spaces
        .release_worktree(&*manager, &docs.id, worktree);

    assert_eq!(goes.await.unwrap(), Some(WorktreeGoes::Now));
    let listed = manager.spaces.listed_worktrees();
    assert!(
        listed.iter().all(|listed| listed.worktree.id != *worktree),
        "{listed:?}"
    );
    let told = shoal_daemon_base::alerts::unread_of(&manager.store.state(), Some(&reader.id));
    let kinds: Vec<AlertKind> = (told.into_iter())
        .map(|alert| alert.resent().kind)
        .collect();
    assert_eq!(kinds, [AlertKind::ReadEnded]);
}
