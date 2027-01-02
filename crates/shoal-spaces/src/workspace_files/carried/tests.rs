use std::path::PathBuf;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::files::{AttachedFile, Attacher, NewFile};
use shoal_protocol::space_names::SpaceSelector;

use super::{CarriedFile, carried, open, record_arrived};
use crate::model::Space;
use crate::refusal::Reason;
use crate::stand_in::Fixture;

async fn attach(
    manager: &Fixture,
    space: &SpaceId,
    name: &str,
    contents: &str,
) -> anyhow::Result<AttachedFile> {
    let path = manager.root.path().join(name);
    std::fs::write(&path, contents)?;
    let file = NewFile {
        path,
        title: Some("Results".into()),
    };
    let space = SpaceSelector::id(space);
    let added = (manager.spaces)
        .add_attached_files(&**manager, &space, vec![file], &Attacher::User)
        .await?;
    added
        .into_iter()
        .next()
        .ok_or_else(|| anyhow::anyhow!("no file"))
}

fn copy_of(file: &AttachedFile) -> PathBuf {
    file.path().expect("a copy here").to_owned()
}

async fn space_with_repository(manager: &Fixture) -> Space {
    let repo = manager.repository("repo").await;
    manager.chat("plan", "chat", Some(&repo), None).await
}

#[tokio::test]
async fn a_move_that_would_leave_a_file_behind_is_refused_and_names_its_record() {
    let manager = Fixture::new().await;
    let space = space_with_repository(&manager).await;
    let kept = attach(&manager, &space.id, "report.md", "first")
        .await
        .unwrap();
    let gone = attach(&manager, &space.id, "report.md", "second")
        .await
        .unwrap();
    let moving = || std::iter::once(&space);
    manager
        .spaces
        .ensure_files_readable(moving())
        .await
        .unwrap();
    std::fs::remove_file(copy_of(&gone)).unwrap();

    let refused = manager.spaces.ensure_files_readable(moving()).await;

    let refused = format!("{:#}", refused.unwrap_err());
    let delete = |file: &AttachedFile| format!("files rm --space {} --id {})", space.id, file.id);
    assert!(refused.contains("report.md"), "{refused}");
    assert!(refused.contains(&delete(&gone)), "{refused}");
    assert!(!refused.contains(&delete(&kept)), "{refused}");
}

/// A package the hub keeps is written while its space works on, so a file it
/// cannot read costs only that file.
#[tokio::test]
async fn a_package_leaves_out_a_file_it_cannot_read_with_a_warning() {
    let manager = Fixture::new().await;
    let space = space_with_repository(&manager).await;
    attach(&manager, &space.id, "kept.md", "kept")
        .await
        .unwrap();
    let gone = attach(&manager, &space.id, "gone.md", "gone")
        .await
        .unwrap();
    std::fs::remove_file(copy_of(&gone)).unwrap();

    let packed = open(carried(&manager.store.state(), &space.id));

    let titles: Vec<_> = (packed.files.iter())
        .map(|(file, _)| (file.place.file_name(), file.title.as_deref(), file.bytes))
        .collect();
    assert_eq!(titles, [(Some("kept.md".as_ref()), Some("Results"), 4)]);
    let [warning] = packed.warnings.as_slice() else {
        panic!("{:?}", packed.warnings);
    };
    assert!(warning.contains("gone.md"), "{warning}");
}

#[tokio::test]
async fn a_moving_space_takes_and_loses_no_file() {
    let manager = Fixture::new().await;
    let space = space_with_repository(&manager).await;
    let file = attach(&manager, &space.id, "notes.md", "plan")
        .await
        .unwrap();
    let moving = space.id.clone();
    (manager.store)
        .write(move |tx| crate::spaces::export::records::tests::moving(tx, &moving))
        .await
        .unwrap();

    let added = attach(&manager, &space.id, "late.md", "late").await;
    let selector = SpaceSelector::id(&space.id);
    let removed = (manager.spaces)
        .remove_attached_files(&*manager, &selector, Vec::new(), vec![file.id])
        .await;
    manager.spaces.remove_idle_files(&*manager).await.unwrap();

    for refused in [added.map(drop), removed.map(drop)] {
        let refused = refused.unwrap_err();
        assert_eq!(
            Reason::of(&refused),
            Some(Reason::MoveInProgress),
            "{refused:#}"
        );
    }
    let files = manager.spaces.attached_files(&selector).await.unwrap();
    assert_eq!(files, std::slice::from_ref(&file));
    assert_eq!(std::fs::read_to_string(copy_of(&file)).unwrap(), "plan");
}

/// The space comes back with a file this machine still keeps and one it got
/// meanwhile.
#[tokio::test]
async fn a_file_that_comes_back_keeps_its_record_and_a_new_one_gets_its_own() {
    let manager = Fixture::new().await;
    let space = space_with_repository(&manager).await;
    let file = attach(&manager, &space.id, "notes.md", "plan")
        .await
        .unwrap();
    let packed = open(carried(&manager.store.state(), &space.id));
    let (mut back, _) = packed.files.into_iter().next().unwrap();
    back.id = 900;
    let mut new = back.clone();
    new.id = 901;
    new.place = PathBuf::from("another/0/added.md");
    let contents = manager.root.path().join("contents");
    std::fs::write(&contents, "plan").unwrap();
    let files = [back, new].map(|file| CarriedFile {
        file,
        contents: contents.clone(),
    });
    let selector = SpaceSelector::id(&space.id);
    (manager.spaces)
        .remove_selected(
            &*manager,
            &selector,
            crate::removal::UnsavedWork::All,
            crate::removal::InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let removed = manager.spaces.removed_space(&selector).await.unwrap();

    let arrivals = (manager.spaces)
        .keep_arrivals(&*manager, &removed, files.to_vec())
        .await
        .unwrap();
    let placed = arrivals.files.clone();
    let ids = (manager.store)
        .write(move |tx| record_arrived(tx, &removed, placed))
        .await
        .unwrap();

    assert_eq!(ids.get(&900), Some(&file.id));
    let listed = manager.spaces.attached_files(&selector).await.unwrap();
    let names: Vec<_> = (listed.iter())
        .map(|file| (Some(&file.id), file.name.as_str()))
        .collect();
    assert_eq!(
        names,
        [(Some(&file.id), "notes.md"), (ids.get(&901), "added.md")]
    );
    for file in &listed {
        assert!(file.expires_at.is_some(), "{file:?}");
        assert_eq!(std::fs::read_to_string(copy_of(file)).unwrap(), "plan");
    }
}

/// An import that records nothing leaves the copies an earlier stay left.
#[tokio::test]
async fn a_failed_import_deletes_only_the_copies_it_made() {
    let manager = Fixture::new().await;
    let space = space_with_repository(&manager).await;
    attach(&manager, &space.id, "notes.md", "plan")
        .await
        .unwrap();
    let packed = open(carried(&manager.store.state(), &space.id));
    let (back, _) = packed.files.into_iter().next().unwrap();
    let mut new = back.clone();
    new.place = PathBuf::from("another/0/added.md");
    let contents = manager.root.path().join("contents");
    std::fs::write(&contents, "plan").unwrap();
    let files = [back, new].map(|file| CarriedFile {
        file,
        contents: contents.clone(),
    });
    let removed = (manager.spaces)
        .present_removal_record(&*manager, &space.id, None, crate::model::EventCause::Manual)
        .await
        .unwrap();

    let arrivals = (manager.spaces)
        .keep_arrivals(&*manager, &removed, files.to_vec())
        .await
        .unwrap();
    let paths: Vec<PathBuf> = (arrivals.files.iter())
        .map(|arrival| arrival.path.clone())
        .collect();
    assert!(paths.iter().all(|path| path.exists()), "{paths:?}");
    arrivals.discard().await;

    let left: Vec<bool> = paths.iter().map(|path| path.exists()).collect();
    assert_eq!(left, [true, false]);
}
