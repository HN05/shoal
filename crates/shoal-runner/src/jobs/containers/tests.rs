use std::collections::HashSet;

use serde_json::json;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::containers::ContainerRuntime::{Docker, Podman};
use shoal_protocol::model::QueuedJob;

use super::{records, records::ContainerJob, unclaimed};
use crate::stand_in::{Fixture, containers::Runtime};

fn space(name: &str) -> SpaceId {
    SpaceId::from(name.to_owned())
}

fn job(name: &str, runtime: shoal_protocol::containers::ContainerRuntime) -> ContainerJob {
    ContainerJob {
        space: space(name),
        runtime,
        removal: None,
    }
}

#[test]
fn the_sweep_takes_the_recorded_and_listed_jobs_no_claim_holds() {
    let cut_short = ContainerJob {
        removal: Some(Runtime::removal(&space("cut-short"))),
        ..job("cut-short", Podman)
    };
    let recorded = vec![cut_short.clone(), job("claimed", Docker)];
    let listed = vec![
        (Docker, space("cut-short")),
        (Docker, space("orphan")),
        (Podman, space("listed-claimed")),
    ];
    let claimed = HashSet::from([space("claimed"), space("listed-claimed")]);
    assert_eq!(
        unclaimed(recorded, listed, &claimed),
        [cut_short, job("orphan", Docker)]
    );
}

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
async fn the_sweep_spares_the_containers_of_a_claimed_job() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let claim = fixture
        .record_claim("claimed", &docker_job(), None, None)
        .await;
    let runner = &fixture.runner;
    (runner.record_container_job(&claim.workspace_id, Docker))
        .await
        .unwrap();
    *runtime.spaces.lock().unwrap() = vec![claim.workspace_id.clone(), space("orphan")];

    runner.sweep_job_containers(&*fixture.daemon).await;

    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [Runtime::removal(&space("orphan"))]);
    assert!(records::get(&runner.store.state(), &claim.workspace_id).is_some());
}

#[tokio::test]
async fn a_removal_cut_short_finishes_from_its_record_once_the_containers_are_gone() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let runner = &fixture.runner;
    let ended = space("ended");
    runner.record_container_job(&ended, Docker).await.unwrap();
    *runtime.spaces.lock().unwrap() = vec![ended.clone()];
    *runtime.refusing.lock().unwrap() = true;

    runner.sweep_job_containers(&*fixture.daemon).await;
    let recorded = records::get(&runner.store.state(), &ended).unwrap();
    assert_eq!(recorded.removal, Some(Runtime::removal(&ended)));

    // The containers went, but not their volume, before the daemon stopped.
    runtime.spaces.lock().unwrap().clear();
    *runtime.refusing.lock().unwrap() = false;
    runner.sweep_job_containers(&*fixture.daemon).await;

    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [Runtime::removal(&ended)]);
    assert_eq!(records::get(&runner.store.state(), &ended), None);
}
