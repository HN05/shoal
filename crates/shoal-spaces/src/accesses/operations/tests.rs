use crate::accesses::records;
use crate::lifecycle::Removal;
use crate::model::{Access, Workspace, WorktreeHold};
use crate::notifications::AlertKind;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::removal::{WorktreeGoes, WorktreeRelease};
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
    assert_eq!(goes.await.unwrap(), WorktreeRelease::Kept);
    let again = manager
        .spaces
        .release_worktree(&*manager, &docs.id, worktree);
    let error = again.await.unwrap_err();
    assert!(error.to_string().contains("no access"), "{error}");
}

#[tokio::test]
async fn a_stopped_worker_moves_to_the_checkout_and_leaves_the_worktree_to_its_holder() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    (manager.spaces)
        .set_worktree_access(
            &*manager,
            &docs.id,
            worktree,
            Access::Read,
            held("keeps it"),
        )
        .await
        .unwrap();

    let released = (manager.spaces)
        .release_worktree(&*manager, &fix.id, worktree)
        .await
        .unwrap();

    assert_eq!(released, WorktreeRelease::Kept);
    let state = manager.store.state();
    let row = shoal_store::spaces::space(&state, &fix.id).unwrap();
    assert_eq!(row.worktree, None);
    assert_eq!(records::access(&state, &fix.id, worktree), None);
    assert!(records::access(&state, &docs.id, worktree).is_some());
}

#[tokio::test]
async fn a_running_worker_s_release_waits_for_its_agent_s_turn() {
    let manager = Fixture::new().await;
    let (fix, _docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    manager.run_agent(&fix.id).await;

    let released = (manager.spaces)
        .release_worktree(&*manager, &fix.id, worktree)
        .await
        .unwrap();

    assert_eq!(released, WorktreeRelease::MovesOut);
    let state = manager.store.state();
    let pending = crate::conversions::pending::conversion(&state, &fix.id).unwrap();
    match pending.map(|conversion| conversion.pending) {
        Some(crate::conversions::pending::Pending::Directory(to)) => {
            assert_eq!((to.worktree, to.releasing.as_ref()), (None, Some(worktree)));
        }
        other => panic!("expected the recorded move out: {other:?}"),
    }
    assert!(records::access(&state, &fix.id, worktree).is_some());
}

#[tokio::test]
async fn the_space_working_in_a_worktree_keeps_its_hold_and_write_access() {
    let manager = Fixture::new().await;
    let (fix, _docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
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

    assert_eq!(
        goes.await.unwrap(),
        WorktreeRelease::Removed(WorktreeGoes::Now)
    );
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

#[tokio::test]
async fn holds_keep_a_worktree_no_remaining_space_works_in() {
    let manager = Fixture::new().await;
    let (fix, docs) = workspaces(&manager).await;
    let worktree = &fix.repository.worktree.id;
    (manager.spaces)
        .set_worktree_access(
            &*manager,
            &docs.id,
            worktree,
            Access::Read,
            held("reviews it"),
        )
        .await
        .unwrap();
    let left = |removed: &[SpaceId]| {
        manager
            .spaces
            .left_to_holders(&[fix.repository_id()], removed)
    };
    assert_eq!(left(&[]), [], "the spaces work in their worktrees");
    let kept = left(std::slice::from_ref(&fix.id));
    let [listed] = &kept[..] else {
        panic!("{kept:?}");
    };
    assert_eq!(&listed.worktree.id, worktree);
    let [holder] = &listed.accessors[..] else {
        panic!("{listed:?}");
    };
    assert_eq!((&holder.id, &holder.hold), (&docs.id, &held("reviews it")));
    assert_eq!(left(&[fix.id.clone(), docs.id.clone()]), []);
}
