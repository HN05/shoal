//! The CI jobs this machine claims from the hub's pool, as its runner
//! queues them in the pool's space and gives them back.
use shoal_protocol::{
    hub::pool::{PooledTask, PooledWork},
    model::QueuedJob,
    placement::snapshot::{Lifetime, Request},
    time::UnixTime,
};
use shoal_runner::jobs::ClaimedHere;

use super::*;
use shoal_protocol::repository::OriginKey;

/// The job `handle` of run 1, which runs on `labels`.
fn queued(handle: &str, labels: &[&str]) -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": handle, "id": 4, "run": 1, "name": "rust", "labels": labels},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap()
}

/// The origin other machines know the fixture's repository by.
async fn origin(fixture: &Fixture) -> OriginKey {
    let repositories = &fixture.manager.repositories;
    let repository = repositories.repository(&fixture.repository).await;
    repository.unwrap().origin_key().unwrap()
}

/// The pooled task of `job` in the space `space` numbered `number`.
async fn pooled(fixture: &Fixture, job: QueuedJob, (space, number): (&str, u32)) -> PooledTask {
    PooledTask {
        space: space.into(),
        number: number.into(),
        name: "rust".parse().unwrap(),
        parent: SpaceId::system(),
        repository: None,
        issues: Vec::new(),
        planning: None,
        request: Request {
            origin: Some(origin(fixture).await),
            base: None,
            agent: None,
            lifetime: Lifetime::Disposable,
            caller: String::new().into(),
            parent: None,
            skipped: Vec::new(),
            origin_elsewhere: false,
            caller_only: Vec::new(),
            holding: Vec::new(),
        },
        priority: None,
        queued_at: UnixTime::now(),
        work: PooledWork::CiJob { job: Box::new(job) },
        assignees: Vec::new(),
    }
}

#[tokio::test]
async fn a_claimed_job_queues_under_the_pools_space_and_number() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let mut task = pooled(&fixture, queued("h1", &["shoal"]), ("pooled-job", 42)).await;
    task.queued_at = UnixTime::from_seconds(100);

    let entry = manager
        .runner
        .queue_claimed_job(&**manager, &task)
        .await
        .unwrap();
    let again = manager
        .runner
        .queue_claimed_job(&**manager, &task)
        .await
        .unwrap();
    assert_eq!(again, entry, "a claim recorded again queues nothing more");
    let entries = job_entries(manager).await;
    assert_eq!(entries.len(), 1, "{entries:?}");
    assert_eq!(entries[0].space_id, Some(task.space.clone()));
    assert_eq!(entries[0].created_at, task.queued_at, "its arrival there");
    let selector = SpaceSelector::id(&task.space);
    let space = manager.spaces.space_with_task(&selector).await.unwrap();
    assert_eq!(space.number, 42);
    let claimed = manager.runner.claimed_job(&task.space).await.unwrap();
    assert_eq!(claimed, ClaimedHere::Waiting);
}

#[tokio::test]
async fn a_claimed_job_admission_starts_waits_until_its_runner_launches() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let task = pooled(&fixture, queued("h1", &["shoal"]), ("pooled-job", 42)).await;
    let entry = manager
        .runner
        .queue_claimed_job(&**manager, &task)
        .await
        .unwrap();

    let started = manager
        .agents
        .queue_start(&**manager, entry.as_str(), false);
    assert_eq!(started.await.unwrap().state, QueueState::Starting);
    let claimed = manager.runner.claimed_job(&task.space).await.unwrap();
    assert_eq!(claimed, ClaimedHere::Waiting);
}

#[tokio::test]
async fn a_claimed_job_its_full_permit_pool_holds_back_reads_as_held() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let task = pooled(&fixture, queued("h1", &["shoal"]), ("pooled-job", 42)).await;
    manager
        .runner
        .queue_claimed_job(&**manager, &task)
        .await
        .unwrap();

    manager
        .runner
        .jobs()
        .found_permits_busy(&fixture.repository);
    let claimed = manager.runner.claimed_job(&task.space).await.unwrap();
    assert_eq!(claimed, ClaimedHere::Held);
}

#[tokio::test]
async fn a_job_given_back_leaves_with_its_space() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let task = pooled(&fixture, queued("h1", &["shoal"]), ("pooled-job", 42)).await;
    manager
        .runner
        .queue_claimed_job(&**manager, &task)
        .await
        .unwrap();

    assert!(manager.runner.drop_claimed_job(&task.space).await.unwrap());
    assert!(job_entries(manager).await.is_empty());
    let claimed = manager.runner.claimed_job(&task.space).await.unwrap();
    assert_eq!(claimed, ClaimedHere::Gone);
    let selector = SpaceSelector::id(&task.space);
    assert!(manager.spaces.space_with_task(&selector).await.is_err());
}

#[tokio::test]
async fn the_runner_runs_a_job_whose_labels_it_has_whatever_its_room() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let origin = origin(&fixture).await;
    manager
        .runner
        .jobs()
        .found_permits_busy(&fixture.repository);
    let runs = |job: QueuedJob| {
        let origin = origin.clone();
        async move {
            (manager.runner)
                .runs_pooled_job(&**manager, &origin, &job)
                .await
                .unwrap()
        }
    };
    assert!(runs(queued("h1", &["shoal"])).await, "a full permit pool");
    assert!(!runs(queued("h2", &["gpu"])).await, "a label it lacks");
    let job = queued("h3", &["shoal"]);
    let elsewhere = OriginKey::of("elsewhere");
    let elsewhere = (manager.runner).runs_pooled_job(&**manager, &elsewhere, &job);
    assert!(!elsewhere.await.unwrap(), "a repository this machine lacks");
}

#[tokio::test]
async fn a_claimed_job_keeps_the_lower_bound_it_carried_into_its_claim() {
    let fixture = fixture(vec![job("h1", 4, 1)], "").await;
    let manager = &fixture.manager;
    // The job as the fixture's forge lists it, which the pool hands on.
    refresh_waiting_jobs(manager).await;
    let listed = job_entries(manager).await.remove(0);
    let space = listed.space_id.clone().unwrap();
    assert!(manager.runner.drop_claimed_job(&space).await.unwrap());
    let bounded = QueuedJob {
        lower_bound: Some(12 << 30),
        ..*listed.job.unwrap()
    };
    let task = pooled(&fixture, bounded, ("pooled-job", 42)).await;
    let entry = manager
        .runner
        .queue_claimed_job(&**manager, &task)
        .await
        .unwrap();

    let started = manager
        .agents
        .queue_start(&**manager, entry.as_str(), false);
    assert_eq!(started.await.unwrap().state, QueueState::Starting);
    let admitted = admitted_jobs(manager).await;
    assert_eq!(admitted.len(), 1, "{admitted:?}");
    claim_job(manager, &admitted[0]).await;

    let claimed = manager.runner.claimed_jobs().await.unwrap();
    let bounds: Vec<_> = claimed.iter().map(|claim| claim.job.lower_bound).collect();
    assert_eq!(bounds, [Some(12 << 30)]);
}
