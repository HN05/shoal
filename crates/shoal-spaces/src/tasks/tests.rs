use shoal_ids::space_ids::SpaceId;

use crate::{
    model::{CleanupReason, SpaceTask},
    stand_in::Fixture,
};

#[tokio::test]
async fn cleanup_keeps_a_task_space_while_its_task_lives() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let task = (manager.spaces)
        .record_task(&repo.id, SpaceTask::SeedBuild)
        .await
        .unwrap();
    let kept = (manager.spaces).keep_reason(&*manager, task.id()).await;
    let kept = kept.unwrap().map(CleanupReason::from);
    assert_eq!(kept, Some(CleanupReason::Task));
}

#[tokio::test]
async fn a_task_space_takes_no_children() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let task = (manager.spaces)
        .record_task(&repo.id, SpaceTask::SeedBuild)
        .await
        .unwrap();
    let parent = task.id().clone();
    let ensured = (manager.spaces.store)
        .write(move |db| {
            crate::tree::ensure_parent(db, Some(&repo.id), &SpaceId::from("child"), &parent)
        })
        .await;
    let refusal = format!("{:#}", ensured.unwrap_err());
    assert!(refusal.contains("seed build"), "{refusal}");
}

#[tokio::test]
async fn only_a_read_selects_a_task_space() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let task = (manager.spaces)
        .record_task(&repo.id, SpaceTask::SeedBuild)
        .await
        .unwrap();
    let selector = shoal_protocol::space_names::SpaceSelector::id(task.id());
    let refusal = format!("{:#}", manager.spaces.space(&selector).await.unwrap_err());
    assert!(refusal.contains("seed build"), "{refusal}");
    let read = manager.spaces.space_with_task(&selector).await.unwrap();
    assert_eq!(read.task(), Some(SpaceTask::SeedBuild));
}

#[tokio::test]
async fn a_task_space_is_recorded_hidden() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let task = (manager.spaces)
        .record_task(&repo.id, SpaceTask::SeedBuild)
        .await
        .unwrap();
    let selector = shoal_protocol::space_names::SpaceSelector::id(task.id());
    let read = manager.spaces.space_with_task(&selector).await.unwrap();
    assert!(read.hidden);
}

#[tokio::test]
async fn a_task_space_is_recorded_below_the_system_space() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let task = (manager.spaces)
        .record_task(&repo.id, SpaceTask::SeedBuild)
        .await
        .unwrap();
    let id = task.id().clone();
    let parent = (manager.spaces.store)
        .read(move |db| crate::tree::parent_id(db, &id))
        .await
        .unwrap();
    assert_eq!(parent, Some(SpaceId::system()));
}
