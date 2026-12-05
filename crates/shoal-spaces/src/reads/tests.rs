use crate::lifecycle::Removal;
use crate::model::{Space, Workspace};
use crate::notifications::AlertKind;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::scope::Caller;
use crate::stand_in::Fixture;
use shoal_core::test_support::repository;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::space_names::SpaceSelector;

/// A registered repository with the ready workspaces `fix` and `docs`, and
/// a chat in it that reads nothing yet.
async fn spaces(manager: &Fixture) -> (Workspace, Workspace, Space) {
    let checkout = repository(manager.root.path(), "repo");
    let repo = manager
        .register_repository(checkout.to_str().unwrap().into(), None, None)
        .await
        .unwrap();
    let create =
        |name: &'static str| manager.create_workspace(&repo.id, name.into(), None, None, None);
    let (fix, docs) = (create("fix").await.unwrap(), create("docs").await.unwrap());
    let chat = manager.chat("talk", "chat", Some(&repo), None).await;
    (fix, docs, chat)
}

fn selector(workspace: &Workspace) -> SpaceSelector {
    SpaceSelector::id(&workspace.id)
}

/// The names of the worktrees the space `id` reads, as its record lists
/// them.
async fn read_names(manager: &Fixture, id: &SpaceId) -> Vec<String> {
    let space = manager.spaces.space_by_id(id).await.unwrap();
    (space.reads.iter())
        .map(|read| read.name.to_string())
        .collect()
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
    (manager
        .spaces
        .remove(&**manager, &selector(workspace), removal))
    .await
    .unwrap();
}

#[tokio::test]
async fn a_space_reads_each_worktree_it_names_with_its_path() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    let read = manager
        .spaces
        .read(&*manager, &chat.id, &[selector(&fix), selector(&docs)])
        .await
        .unwrap();
    let read: Vec<_> = (read.iter())
        .map(|read| (read.name.to_string(), read.path.clone()))
        .collect();
    assert_eq!(
        read,
        [
            ("docs".into(), docs.path.clone()),
            ("fix".into(), fix.path.clone())
        ]
    );
    // Reading one again changes nothing; the workspace lists its reader.
    (manager.spaces.read(&*manager, &chat.id, &[selector(&fix)]))
        .await
        .unwrap();
    assert_eq!(read_names(&manager, &chat.id).await, ["docs", "fix"]);
    let readers = manager.spaces.readers(&fix.id).await.unwrap();
    assert_eq!(readers.len(), 1);
    assert_eq!(readers[0].id, chat.id);
}

#[tokio::test]
async fn a_space_reads_neither_itself_nor_a_space_without_a_worktree() {
    let manager = Fixture::new().await;
    let (fix, _, chat) = spaces(&manager).await;
    let own = [selector(&fix)];
    let error = manager
        .spaces
        .read(&*manager, &fix.id, &own)
        .await
        .unwrap_err();
    assert!(error.to_string().contains("its own worktree"), "{error}");
    let chat_read = [SpaceSelector::id(&chat.id)];
    let read = manager.spaces.read(&*manager, &fix.id, &chat_read);
    assert!(read.await.is_err());
    assert!(read_names(&manager, &fix.id).await.is_empty());
}

#[tokio::test]
async fn unread_ends_only_what_the_space_reads_and_refuses_the_rest_first() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    (manager.spaces.read(&*manager, &chat.id, &[selector(&fix)]))
        .await
        .unwrap();
    let both = [selector(&fix), selector(&docs)];
    let error = manager.spaces.unread(&chat.id, &both).await.unwrap_err();
    assert!(error.to_string().contains("does not read"), "{error}");
    assert_eq!(read_names(&manager, &chat.id).await, ["fix"]);
    let left = manager.spaces.unread(&chat.id, &[selector(&fix)]).await;
    assert!(left.unwrap().is_empty());
}

#[tokio::test]
async fn removing_a_read_workspace_ends_its_reading_tells_the_reader_and_keeps_it() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    let both = [selector(&fix), selector(&docs)];
    (manager.spaces.read(&*manager, &chat.id, &both))
        .await
        .unwrap();
    remove(&manager, &fix).await;
    assert_eq!(read_names(&manager, &chat.id).await, ["docs"]);
    let told = (manager.store)
        .read(move |db| shoal_daemon_base::alerts::unread_of(db, Some(&chat.id)))
        .await
        .unwrap();
    let kinds: Vec<AlertKind> = (told.into_iter())
        .map(|alert| alert.resent().kind)
        .collect();
    assert_eq!(kinds, [AlertKind::ReadEnded]);
}

#[tokio::test]
async fn a_recorded_start_reads_what_is_left_and_warns_of_a_worktree_gone_since() {
    let manager = Fixture::new().await;
    let (fix, docs, chat) = spaces(&manager).await;
    remove(&manager, &fix).await;
    let both = [selector(&fix), selector(&docs)];
    let (read, warnings) = (manager.spaces.read_for_start(&*manager, &chat.id, &both)).await;
    let read: Vec<_> = (read.unwrap().iter())
        .map(|read| read.name.to_string())
        .collect();
    assert_eq!(read, ["docs"]);
    assert_eq!(warnings.len(), 1, "{warnings:?}");
    assert!(warnings[0].contains(fix.id.as_str()), "{}", warnings[0]);
}

#[tokio::test]
async fn a_start_s_checked_reads_name_each_worktree_by_its_id() {
    let manager = Fixture::new().await;
    let (fix, ..) = spaces(&manager).await;
    let by_number = SpaceSelector::parse(&fix.number.to_string()).unwrap();
    let checked = (manager
        .spaces
        .check_reads(&*manager, Caller::root(), &[by_number]))
    .await
    .unwrap();
    assert_eq!(checked, [selector(&fix)]);
}
