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

/// The job `handle` of run 1, which runs on `labels`.
fn queued(handle: &str, labels: &[&str]) -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": handle, "id": 4, "run": 1, "name": "rust", "labels": labels},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap()
}

/// The origin other machines know the fixture's repository by.
async fn origin(fixture: &Fixture) -> String {
    let repositories = &fixture.manager.repositories;
    let source = repositories
        .repository(&fixture.repository)
        .await
        .unwrap()
        .source;
    shoal_git::origins()
        .identity(&source)
        .await
        .unwrap()
        .unwrap()
}

/// The pooled task of `job` in the space `space` numbered `number`.
async fn pooled(fixture: &Fixture, job: QueuedJob, (space, number): (&str, u32)) -> PooledTask {
    PooledTask {
        space: space.into(),
        number: number.into(),
        name: "rust".parse().unwrap(),
        parent: Some(SpaceId::system()),
        repository: None,
        issues: Vec::new(),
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
    let task = pooled(&fixture, queued("h1", &["shoal"]), ("pooled-job", 42)).await;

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
async fn the_runner_takes_only_a_job_whose_labels_it_has() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let origin = origin(&fixture).await;
    let runner = &manager.runner;
    let takes = |job: QueuedJob, origin: String| async move {
        runner
            .takes_pooled_job(&**manager, &origin, &job)
            .await
            .unwrap()
    };
    assert!(takes(queued("h1", &["shoal"]), origin.clone()).await);
    assert!(!takes(queued("h2", &["gpu"]), origin).await);
    let elsewhere = takes(queued("h3", &["shoal"]), "elsewhere".into()).await;
    assert!(!elsewhere, "a repository this machine lacks");
}

#[tokio::test]
async fn the_runner_takes_no_job_of_a_repository_whose_permit_pool_it_found_full() {
    let fixture = fixture(Vec::new(), "").await;
    let manager = &fixture.manager;
    let origin = origin(&fixture).await;
    let job = queued("h1", &["shoal"]);
    manager
        .runner
        .jobs()
        .found_permits_busy(&fixture.repository);
    let takes = manager.runner.takes_pooled_job(&**manager, &origin, &job);
    assert!(!takes.await.unwrap(), "it would give the job back again");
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
}
