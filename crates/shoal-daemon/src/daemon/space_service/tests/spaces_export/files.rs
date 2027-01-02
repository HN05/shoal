//! A moved space's attached files, and those of the posts in its threads,
//! open where it arrives.
use std::path::Path;

use shoal_ids::space_ids::SpaceId;
use shoal_protocol::files::{AttachedFile, Attacher, FileSource, NewFile};
use shoal_protocol::references::WrittenIn;
use shoal_protocol::space_names::SpaceSelector;
use shoal_protocol::threads::{NewPost, Thread, ThreadKind, ThreadNumber, ThreadOpening};

use super::transfer::{exporter, importer};
use crate::daemon::Manager;
use crate::daemon::test_support::{caller_in, import_file, move_to_file};
use crate::model::{Repository, Workspace};
use crate::removal::{InspectionPolicy, UnsavedWork};
use crate::transfer::Carrying;

async fn workspace(manager: &Manager, repo: &Repository, name: &str) -> Workspace {
    (manager.create_workspace(&repo.id, name.into(), None, None, None))
        .await
        .unwrap()
}

fn written(directory: &Path, name: &str, contents: &str) -> NewFile {
    let path = directory.join(name);
    std::fs::write(&path, contents).unwrap();
    path.into()
}

async fn attach(manager: &Manager, space: &SpaceId, file: NewFile) -> AttachedFile {
    let space = SpaceSelector::id(space);
    let added = (manager.spaces)
        .add_attached_files(manager, &space, vec![file], &Attacher::User)
        .await
        .unwrap();
    added.into_iter().next().unwrap()
}

async fn files(manager: &Manager, space: &SpaceId) -> Vec<AttachedFile> {
    let space = SpaceSelector::id(space);
    manager.spaces.attached_files(&space).await.unwrap()
}

fn contents(file: &AttachedFile) -> String {
    std::fs::read_to_string(file.path().unwrap()).unwrap()
}

async fn post(manager: &Manager, space: &SpaceId, number: ThreadNumber, file: NewFile) -> Thread {
    let post = NewPost {
        text: "See the file".into(),
        ..NewPost::default()
    };
    (manager.coordination.post_to_thread(
        manager,
        &caller_in(&SpaceSelector::id(space)),
        number,
        post,
        vec![file],
        Vec::new(),
        Vec::new(),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap()
}

/// Move `space` into a package, which ends it here, and give the package.
async fn moved(manager: &Manager, space: &SpaceId) -> (Vec<String>, Vec<u8>) {
    let directory = tempfile::tempdir().unwrap();
    let file = directory.path().join("moved.shoal");
    let selector = SpaceSelector::id(space);
    let (exported, _) = move_to_file(
        manager,
        &selector,
        UnsavedWork::All,
        file.clone(),
        &Carrying::Subtree,
    )
    .await
    .unwrap();
    (exported.warnings, std::fs::read(file).unwrap())
}

/// The moving space asks with a file, and the holder, which stays, answers
/// with one of its own.
#[tokio::test]
async fn a_moved_space_keeps_its_files_and_those_of_its_threads_posts() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (target, importing, target_repo) = importer(&origin).await;
    let moving = workspace(&exporting, &source_repo, "moving").await;
    let holder = workspace(&exporting, &source_repo, "holder").await;
    let bundle = NewFile {
        title: Some("Commits".into()),
        ..written(source.path(), "work.bundle", "commits")
    };
    attach(&exporting, &moving.id, bundle).await;
    let asked = (exporting.coordination.open_thread(
        &*exporting,
        &caller_in(&SpaceSelector::id(&moving.id)),
        ThreadOpening::named("Which plan?"),
        Some(ThreadKind::Question),
        Some(&SpaceSelector::id(&holder.id)),
        &WrittenIn::HERE,
    ))
    .await
    .unwrap();
    let plan = written(source.path(), "plan.md", "the plan");
    let number = ThreadNumber::Own(asked.number.item);
    post(&exporting, &moving.id, number, plan).await;
    let answer = written(source.path(), "answer.md", "the answer");
    let of_holder = asked.number_of(&holder.id).unwrap();
    let number = ThreadNumber::Own(of_holder.item);
    post(&exporting, &holder.id, number, answer).await;

    let (warnings, package) = moved(&exporting, &moving.id).await;
    let left_out = (warnings.iter()).any(|warning| warning.contains("attached file"));
    assert!(!left_out, "{warnings:?}");
    import_file(&importing, Some(&target_repo), &package)
        .await
        .unwrap();

    let arrived = files(&importing, &moving.id).await;
    let listed: Vec<_> = (arrived.iter())
        .map(|file| {
            let title = file.title.as_deref();
            (file.name.as_str(), title, file.source, contents(file))
        })
        .collect();
    let thread = FileSource::Thread;
    assert_eq!(
        listed,
        [
            (
                "work.bundle",
                Some("Commits"),
                FileSource::Added,
                "commits".to_owned()
            ),
            ("plan.md", None, thread, "the plan".to_owned()),
            ("answer.md", None, thread, "the answer".to_owned()),
        ]
    );
    for file in &arrived {
        assert!(file.path().unwrap().starts_with(target.path()), "{file:?}");
        assert_eq!(file.expires_at, None, "{file:?}");
    }
    let caller = caller_in(&SpaceSelector::id(&moving.id));
    let number = ThreadNumber::Own(asked.number.item);
    let thread = (importing.coordination.thread(&*importing, &caller, number))
        .await
        .unwrap();
    let posted: Vec<Vec<i64>> = (thread.posts.iter())
        .map(|post| post.files.iter().map(|file| file.id).collect())
        .collect();
    assert_eq!(posted, [[arrived[1].id], [arrived[2].id]]);
}

#[tokio::test]
async fn a_space_that_comes_back_keeps_its_files_and_brings_new_ones() {
    let (here, home, home_repo, origin) = exporter().await;
    let (there, away, away_repo) = importer(&origin).await;
    let moving = workspace(&home, &home_repo, "moving").await;
    let first = attach(&home, &moving.id, written(here.path(), "a.md", "first")).await;

    let (_, package) = moved(&home, &moving.id).await;
    import_file(&away, Some(&away_repo), &package)
        .await
        .unwrap();
    attach(&away, &moving.id, written(there.path(), "b.md", "second")).await;
    let (_, package) = moved(&away, &moving.id).await;
    import_file(&home, Some(&home_repo), &package)
        .await
        .unwrap();

    let back = files(&home, &moving.id).await;
    let listed: Vec<_> = (back.iter())
        .map(|file| (file.name.as_str(), contents(file)))
        .collect();
    let expected = [("a.md", "first".to_owned()), ("b.md", "second".to_owned())];
    assert_eq!(listed, expected);
    assert_eq!(back[0], first);
}

#[tokio::test]
async fn a_removed_space_s_package_carries_its_files_and_a_copy_s_none() {
    let (source, exporting, source_repo, origin) = exporter().await;
    let (_target, importing, target_repo) = importer(&origin).await;
    let space = workspace(&exporting, &source_repo, "space").await;
    attach(
        &exporting,
        &space.id,
        written(source.path(), "a.md", "notes"),
    )
    .await;
    let selector = SpaceSelector::id(&space.id);

    let file = source.path().join("copy.shoal");
    let copied = (exporting.spaces)
        .copy_space(&*exporting, &selector, None, file, &Carrying::Subtree)
        .await
        .unwrap();
    (exporting.spaces)
        .remove_selected(
            &*exporting,
            &selector,
            UnsavedWork::All,
            InspectionPolicy::GitOnly,
        )
        .await
        .unwrap();
    let file = source.path().join("removed.shoal");
    (exporting.spaces)
        .export_removed_space(&*exporting, &selector, file.clone(), &Carrying::Subtree)
        .await
        .unwrap();
    let package = std::fs::read(file).unwrap();
    import_file(&importing, Some(&target_repo), &package)
        .await
        .unwrap();

    assert!(copied.manifest.space.files.is_empty());
    let arrived = files(&importing, &space.id).await;
    let listed: Vec<String> = arrived.iter().map(contents).collect();
    assert_eq!(listed, ["notes"]);
}
