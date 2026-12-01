use super::{Attacher, FileSource, chat, workspace};
use crate::daemon::scope::Caller;
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::{
    daemon::{Manager, test_support::manager},
    model::SpaceKind,
};
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::assignments::Done;
use shoal_protocol::events::{EventItem, FileEventDetails, FileEventKind};
use shoal_protocol::space_names::SpaceSelector;

/// The journal's file events, oldest first.
async fn file_events(manager: &Manager) -> Vec<FileEventDetails> {
    manager
        .space_events(None, 1000)
        .await
        .unwrap()
        .into_iter()
        .filter_map(|item| match item {
            EventItem::File(event) => Some(event.details),
            _ => None,
        })
        .collect()
}

/// The kind, file name and source of each event.
fn summary(events: &[FileEventDetails]) -> Vec<(FileEventKind, &str, FileSource)> {
    events
        .iter()
        .map(|event| (event.kind, event.file.name.as_str(), event.file.source))
        .collect()
}

async fn remove(manager: &Manager, id: &SpaceId) {
    manager
        .spaces
        .remove_selected(
            manager,
            &SpaceSelector::id(id),
            crate::removal::UnsavedWork::default(),
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
}

#[tokio::test]
async fn every_route_records_one_added_event_per_file() {
    use FileEventKind::Added;
    let (temp, manager) = manager().await;
    let workspace = workspace(&temp, &manager).await;
    let (log, shot) = (temp.path().join("crash.log"), temp.path().join("shot.png"));
    std::fs::write(&log, "panic").unwrap();
    std::fs::write(&shot, "image").unwrap();
    // Sending the same files again keeps their records, so adds nothing.
    for _ in 0..2 {
        manager
            .coordination
            .send_space_message(
                &*manager,
                Caller::user(),
                &SpaceSelector::id(&workspace.id),
                "See".into(),
                vec![log.clone().into(), shot.clone().into()],
            )
            .await
            .unwrap();
    }
    manager
        .spaces
        .add_attached_files(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec![crate::daemon::workspace_files::NewFile {
                path: log.clone(),
                title: Some("Crash log".into()),
            }],
            &Attacher::User,
        )
        .await
        .unwrap();
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            Done {
                results: vec![shot.into()],
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();

    let events = file_events(&manager).await;
    assert_eq!(
        summary(&events),
        [
            (Added, "crash.log", FileSource::Message),
            (Added, "shot.png", FileSource::Message),
            (Added, "crash.log", FileSource::Added),
            (Added, "shot.png", FileSource::Result),
        ]
    );
    let listed = manager
        .spaces
        .attached_files(&SpaceSelector::id(&workspace.id))
        .await
        .unwrap();
    let added = &events[2];
    assert_eq!(
        (&added.file.space.id, added.file.space.kind),
        (&workspace.id, SpaceKind::Workspace)
    );
    assert_eq!(
        added.repository_id.as_ref(),
        workspace.repository_id.as_ref()
    );
    // The event's file is the record as `shoal files` lists it.
    assert_eq!(added.file, listed[2]);
    assert_eq!(added.file.title.as_deref(), Some("Crash log"));
    assert_eq!(added.file.attached_by, Attacher::User);

    let item = manager.space_events(None, 1000).await.unwrap();
    let line = item
        .iter()
        .find(|item| matches!(item, EventItem::File(_)))
        .map(serde_json::to_value)
        .unwrap()
        .unwrap();
    assert_eq!(line["type"], "file");
    assert_eq!(line["kind"], "file_added");
    assert_eq!(line["file"]["space"]["name"], workspace.name.as_str());
}

#[tokio::test]
async fn every_deletion_records_one_removed_event_per_file() {
    use FileEventKind::Removed;
    let (temp, manager) = manager().await;
    let workspace = workspace(&temp, &manager).await;
    let child = manager
        .spaces
        .create_child(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            "audit".into(),
            None,
            Default::default(),
        )
        .await
        .unwrap();
    let file = |name: &str| {
        let path = temp.path().join(name);
        std::fs::write(&path, name).unwrap();
        crate::daemon::workspace_files::NewFile::from(path)
    };
    let attach = |space: SpaceId, name: &str| {
        let file = file(name);
        let manager = &manager;
        async move {
            manager
                .spaces
                .add_attached_files(
                    &**manager,
                    &SpaceSelector::from(&space),
                    vec![file],
                    &Attacher::User,
                )
                .await
                .unwrap();
        }
    };
    // `shoal files rm --all`, which also takes kept results, so goes first.
    attach(workspace.id.clone(), "idle.md").await;
    manager.spaces.remove_idle_files(&*manager).await.unwrap();
    attach(workspace.id.clone(), "deleted.md").await;
    attach(child.id.clone(), "removed.md").await;
    for result in ["expired.md", "low-disk.md"] {
        let audit = manager
            .spaces
            .create_child(
                &*manager,
                &SpaceSelector::id(&workspace.id),
                result.trim_end_matches(".md").into(),
                None,
                Default::default(),
            )
            .await
            .unwrap();
        manager
            .spaces
            .mark_space_done(
                &*manager,
                &SpaceSelector::id(&audit.id),
                Done {
                    results: vec![file(result)],
                    ..Done::default()
                },
                &Attacher::User,
            )
            .await
            .unwrap();
        remove(&manager, &audit.id).await;
    }

    // `shoal files rm`
    manager
        .spaces
        .remove_attached_files(
            &*manager,
            &SpaceSelector::id(&workspace.id),
            vec!["deleted.md".into()],
            vec![],
        )
        .await
        .unwrap();
    // Removal keeps every file.
    manager
        .spaces
        .mark_space_done(
            &*manager,
            &SpaceSelector::id(&child.id),
            Done {
                results: vec![file("kept.md")],
                ..Done::default()
            },
            &Attacher::User,
        )
        .await
        .unwrap();
    remove(&manager, &child.id).await;
    // The retention sweep deletes the results whose removal record is gone.
    let expired = manager
        .spaces
        .kept_results()
        .await
        .unwrap()
        .into_iter()
        .find(|space| space.name == "expired")
        .unwrap();
    let id = expired.id.clone();
    manager
        .store
        .write(move |db| {
            db.execute("DELETE FROM removed_space_files WHERE space_id=?1", [id])?;
            Ok(())
        })
        .await
        .unwrap();
    manager.spaces.expire_results(&*manager).await.unwrap();
    // Disk cleanup
    let low = manager
        .spaces
        .kept_results()
        .await
        .unwrap()
        .into_iter()
        .find(|space| space.name == "low-disk")
        .unwrap();
    assert!(
        manager
            .spaces
            .delete_results_in(&*manager, &low, |_| true)
            .await
            .unwrap()
    );
    // The repository's removal deletes what is left.
    remove(&manager, &workspace.id).await;
    manager
        .repositories
        .remove(&*manager, workspace.repository())
        .await
        .unwrap();

    let events = file_events(&manager).await;
    let removed: Vec<_> = events
        .into_iter()
        .filter(|event| event.kind == Removed)
        .collect();
    assert_eq!(
        summary(&removed),
        [
            (Removed, "idle.md", FileSource::Added),
            (Removed, "deleted.md", FileSource::Added),
            (Removed, "expired.md", FileSource::Result),
            (Removed, "low-disk.md", FileSource::Result),
            (Removed, "removed.md", FileSource::Added),
            (Removed, "kept.md", FileSource::Result),
        ]
    );
    // A removed workspace's events keep its identity.
    let gone = &removed[2];
    assert_eq!(
        (&gone.file.space.id, gone.file.space.kind),
        (&expired.id, SpaceKind::Workspace)
    );
    assert_eq!(gone.file.space.name, "expired");
    assert_eq!(
        gone.repository_id.as_ref(),
        workspace.repository_id.as_ref()
    );
}

#[tokio::test]
async fn a_chats_file_events_name_the_chat() {
    use FileEventKind::{Added, Removed};
    let (temp, manager) = manager().await;
    let workspace = workspace(&temp, &manager).await;
    let chat = chat(&manager, &workspace, "planning").await;
    let report = temp.path().join("report.md");
    std::fs::write(&report, "Plan").unwrap();
    manager
        .spaces
        .add_attached_files(
            &*manager,
            &SpaceSelector::id(&chat.id),
            vec![report.into()],
            &Attacher::User,
        )
        .await
        .unwrap();
    manager.agents.end_executions(&*manager, &chat.id).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&chat.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    manager
        .store
        .write(|db| {
            db.execute("UPDATE removed_space_files SET expires_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    manager.spaces.expire_results(&*manager).await.unwrap();

    let events = file_events(&manager).await;
    assert_eq!(
        summary(&events),
        [
            (Added, "report.md", FileSource::Added),
            (Removed, "report.md", FileSource::Added),
        ]
    );
    for event in &events {
        assert_eq!(
            (&event.file.space.id, event.file.space.kind),
            (&chat.id, SpaceKind::Chat)
        );
        assert_eq!(event.file.space.name, "planning");
    }
}

#[tokio::test]
async fn the_file_events_of_a_chat_without_a_repository_name_none() {
    use FileEventKind::{Added, Removed};
    let (temp, manager) = manager().await;
    let new = crate::daemon::chats::NewChat {
        pooled: None,
        disposable: false,
        priority: None,
        narrowing: Default::default(),
        name: "master".into(),
        agent: "claude".into(),
        mode: "orchestrate".into(),
        origin: None,
        parent: None,
    };
    let chat = manager
        .spaces
        .start_new_chat(&*manager, None, None, new)
        .await
        .unwrap();
    let chat = manager.run_chat_agent(chat, None).await.unwrap();
    let report = temp.path().join("report.md");
    std::fs::write(&report, "Plan").unwrap();
    manager
        .spaces
        .add_attached_files(
            &*manager,
            &SpaceSelector::id(&chat.id),
            vec![report.into()],
            &Attacher::User,
        )
        .await
        .unwrap();
    manager.agents.end_executions(&*manager, &chat.id).await;
    manager
        .spaces
        .remove_selected(
            &*manager,
            &SpaceSelector::id(&chat.id),
            UnsavedWork::default(),
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    manager
        .store
        .write(|db| {
            db.execute("UPDATE removed_space_files SET expires_at=0", [])?;
            Ok(())
        })
        .await
        .unwrap();
    manager.spaces.expire_results(&*manager).await.unwrap();

    let events = file_events(&manager).await;
    assert_eq!(
        summary(&events),
        [
            (Added, "report.md", FileSource::Added),
            (Removed, "report.md", FileSource::Added),
        ]
    );
    for event in &events {
        assert_eq!(
            (&event.file.space.id, event.file.space.kind),
            (&chat.id, SpaceKind::Chat)
        );
        assert_eq!(event.repository_id, None);
    }
}
