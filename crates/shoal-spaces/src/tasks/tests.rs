use shoal_ids::{repository_ids::RepositoryId, space_ids::SpaceId};
use shoal_protocol::space_names::{SpaceName, SpaceSelector};
use shoal_store::journal::retention::deletion;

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
            crate::tree::ensure_parent(
                &db.state(),
                Some(&repo.id),
                &SpaceId::from("child"),
                &parent,
            )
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
async fn a_queue_entry_s_lookup_selects_a_task_space_that_other_requests_refuse() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    for task in [SpaceTask::SeedBuild, SpaceTask::CiJob] {
        let recorded = (manager.spaces).record_task(&repo.id, task).await.unwrap();
        let selector = SpaceSelector::id(recorded.id());
        let refused = (manager.spaces).space_anywhere(&*manager, &selector);
        let refusal = format!("{:#}", refused.await.unwrap_err());
        assert!(refusal.contains(task.label()), "{refusal}");
        let located = (manager.spaces).space_with_task_anywhere(&*manager, &selector);
        assert_eq!(located.await.unwrap().id(), recorded.id());
    }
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
        .read(move |db| crate::tree::parent_id(db.state(), &id))
        .await
        .unwrap();
    assert_eq!(parent, SpaceId::system());
}

/// Record a waiting CI job's space named `name`, as its queueing does.
async fn job_space(manager: &Fixture, repository: &RepositoryId, name: &str) -> SpaceId {
    let (records, repository) = (manager.spaces.records.clone(), repository.clone());
    let name = SpaceName::derive(name, "ci");
    (manager.spaces.store)
        .write(move |tx| super::record_job_space(tx, &*records, &repository, &name))
        .await
        .unwrap()
}

#[tokio::test]
async fn a_waiting_job_s_space_is_named_for_it_and_hidden_below_the_system_space() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let id = job_space(&manager, &repo.id, "rust").await;

    let read = (manager.spaces)
        .space_with_task(&SpaceSelector::id(&id))
        .await
        .unwrap();
    assert_eq!(read.task(), Some(SpaceTask::CiJob));
    assert_eq!(read.name.as_str(), "rust");
    assert!(read.hidden);
    assert!(read.number.get() > 0, "{:?}", read.number);
    let parent = (manager.spaces.store)
        .read(move |db| crate::tree::parent_id(db.state(), &id))
        .await
        .unwrap();
    assert_eq!(parent, SpaceId::system());
}

#[tokio::test]
async fn a_claim_takes_a_job_s_space_with_its_number_and_gives_it_back() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let id = job_space(&manager, &repo.id, "rust").await;
    let selector = SpaceSelector::id(&id);
    let waiting = manager.spaces.space_with_task(&selector).await.unwrap();

    let taken = id.clone();
    let number = (manager.spaces.store)
        .write(move |tx| super::take_for_workspace(tx, &taken))
        .await
        .unwrap();
    assert_eq!(number, waiting.number);
    let claimed = manager.spaces.space_with_task(&selector).await.unwrap();
    assert_eq!((claimed.task(), claimed.hidden), (None, false));

    let returned = id.clone();
    (manager.spaces.store)
        .write(move |tx| super::return_to_task(tx, &returned, SpaceTask::CiJob))
        .await
        .unwrap();
    let again = manager.spaces.space_with_task(&selector).await.unwrap();
    assert_eq!(again.task(), Some(SpaceTask::CiJob));
    assert!(again.hidden);
    assert_eq!(again.number, waiting.number);
}

#[tokio::test]
async fn a_job_that_leaves_unclaimed_frees_its_space_but_not_one_a_claim_took() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let (waiting, claimed) = (
        job_space(&manager, &repo.id, "waiting").await,
        job_space(&manager, &repo.id, "claimed").await,
    );
    let ids = (waiting.clone(), claimed.clone());
    (manager.spaces.store)
        .write(move |tx| {
            super::take_for_workspace(tx, &ids.1)?;
            super::remove_job_space(tx, &ids.0)?;
            super::remove_job_space(tx, &ids.1)
        })
        .await
        .unwrap();

    let state = manager.spaces.store.state();
    assert_eq!(super::task(&state, &waiting), None);
    assert_eq!(super::task(&state, &claimed), Some(None));
}

#[tokio::test]
async fn a_pooled_job_s_space_claimed_again_journals_its_creation_once() {
    let manager = Fixture::new().await;
    let repo = manager.repository("repo").await;
    let (records, repository) = (manager.spaces.records.clone(), repo.id.clone());
    let id = SpaceId::generate();
    let space = id.clone();
    (manager.spaces.store)
        .write(move |tx| {
            let name = SpaceName::derive("rust", "ci");
            let number = shoal_ids::space_ids::SpaceNumber::new(7);
            // Each claim records the space the pool keeps, and each give-back
            // removes it here.
            for _ in 0..3 {
                super::record_pooled_job_space(
                    tx,
                    &*records,
                    &repository,
                    (&space, &name, number),
                )?;
                assert!(deletion(&tx.state(), &space).is_none());
                shoal_store::test_support::journal::retime_newest(
                    tx,
                    crate::time::UnixTime::from_seconds(1),
                )?;
                super::remove_job_space(tx, &space)?;
                let state = tx.state();
                let removed = deletion(&state, &space).unwrap();
                assert_eq!(removed.repository_id.as_ref(), Some(&repository));
                assert!(removed.removed_at.seconds() > 1, "{removed:?}");
            }
            Ok(())
        })
        .await
        .unwrap();

    let kinds = (manager.spaces.store)
        .read(move |db| shoal_store::test_support::journal::kinds(db, &id))
        .await
        .unwrap();
    assert_eq!(kinds, ["created"]);
}

#[tokio::test]
async fn a_running_job_s_task_space_takes_only_a_stop_a_removal_and_its_runner() {
    let claims = crate::stand_in::job_records::Claimed::default();
    let held = claims.clone();
    let manager = Fixture::supplying(crate::stand_in::CONFIG, move |supplied| {
        supplied.alone();
        supplied.job_records = Box::new(held.clone());
    })
    .await;
    let repo = manager.repository("repo").await;
    let id = job_space(&manager, &repo.id, "rust").await;
    let selector = SpaceSelector::id(&id);
    let checked = async |check| {
        let target = Some(crate::protocol::Target::Space(&selector));
        let caller = crate::scope::Caller::root();
        (manager
            .spaces
            .check_target(&*manager, Some(check), target, caller))
        .await
    };
    use crate::target_checks::{AgentEvent, LifecycleEvent, TargetCheck};
    let reaching = [
        TargetCheck::JobSpace,
        TargetCheck::Lifecycle(LifecycleEvent::Remove),
        TargetCheck::Agent(AgentEvent::Stop),
    ];

    // While the job waits, its space refuses every one of them.
    assert!(manager.spaces.space(&selector).await.is_err());
    for check in reaching {
        assert!(checked(check).await.is_err(), "{check:?}");
    }

    claims.0.lock().unwrap().insert(id.clone());
    let selected = manager.spaces.space(&selector).await.unwrap();
    assert_eq!(selected.task(), Some(SpaceTask::CiJob));
    for check in reaching {
        assert!(checked(check).await.is_ok(), "{check:?}");
    }
    let refusal = format!("{:#}", checked(TargetCheck::Space).await.unwrap_err());
    assert!(refusal.contains("CI job"), "{refusal}");
}
