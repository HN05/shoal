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
