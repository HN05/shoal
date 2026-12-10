use serde_json::json;
use shoal_protocol::model::QueuedJob;

use crate::jobs::claimed::records;
use crate::stand_in::{Fixture, containers::Runtime};

async fn fixture(runtime: &Runtime) -> Fixture {
    let supplied = runtime.clone();
    Fixture::supplying("", move |daemon| {
        daemon.job_containers = Box::new(supplied);
    })
    .await
}

fn docker_job() -> QueuedJob {
    serde_json::from_value(json!({
        "job": {"handle": "h", "id": 1, "run": 1, "name": "build", "labels": ["docker"]},
        "run": {"url": "https://forge.example/team/repo/actions/runs/1", "workflow": "ci.yml", "commit": "abc", "trigger": "other"},
    }))
    .unwrap()
}

#[tokio::test]
async fn the_container_sweep_removes_only_the_jobs_no_longer_claimed() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let claim = fixture
        .record_claim("claimed", &docker_job(), None, None)
        .await;
    let ended = shoal_ids::space_ids::SpaceId::from("ended".to_owned());
    *runtime.spaces.lock().unwrap() = vec![claim.workspace_id.clone(), ended.clone()];

    fixture.runner.sweep_job_containers(&*fixture.daemon).await;

    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [Runtime::removal(&ended)]);
}

#[tokio::test]
async fn a_removal_cut_short_finishes_from_its_record_once_the_containers_are_gone() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let job = fixture
        .record_claim("claimed", &docker_job(), None, None)
        .await;
    let space = job.workspace_id.clone();
    *runtime.spaces.lock().unwrap() = vec![space.clone()];
    *runtime.refusing.lock().unwrap() = true;
    let recorded = || {
        let claim = records::get(&fixture.runner.store.state(), &job.id).unwrap();
        claim.container_removal
    };

    let refused = fixture.runner.remove_job_containers(&*fixture.daemon, &job);
    assert!(refused.await.is_err());
    assert_eq!(recorded(), Some(Runtime::removal(&space)));

    // The containers went, but not their volume, before the daemon stopped.
    runtime.spaces.lock().unwrap().clear();
    *runtime.refusing.lock().unwrap() = false;
    let removed = fixture.runner.remove_job_containers(&*fixture.daemon, &job);
    removed.await.unwrap();

    let removals = runtime.removed.lock().unwrap().clone();
    assert_eq!(removals, [Runtime::removal(&space)]);
    assert_eq!(recorded(), None);
}
