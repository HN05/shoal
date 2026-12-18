use std::collections::HashSet;

use serde_json::json;
use shoal_ids::space_ids::SpaceId;
use shoal_protocol::model::QueuedJob;

use shoal_daemon_base::containers::{JobContainerHosts, JobContainerRemoval};

use super::{container_hosts, records, records::ContainerJob, unclaimed};
use crate::stand_in::{Fixture, containers::Runtime};

fn space(name: &str) -> SpaceId {
    SpaceId::from(name.to_owned())
}

const DOCKER: &str = "unix:///var/run/docker.sock";
const PODMAN: &str = "unix:///run/user/501/podman/podman.sock";

fn job(name: &str, docker_host: &str) -> ContainerJob {
    ContainerJob {
        space: space(name),
        docker_host: docker_host.to_owned(),
        removal: None,
    }
}

#[test]
fn the_sweep_takes_the_recorded_and_listed_jobs_no_claim_holds() {
    let cut_short = ContainerJob {
        removal: Some(Runtime::removal(&space("cut-short"))),
        ..job("cut-short", PODMAN)
    };
    let recorded = vec![cut_short.clone(), job("claimed", DOCKER)];
    let listed = vec![
        (DOCKER.to_owned(), space("cut-short")),
        (DOCKER.to_owned(), space("orphan")),
        (PODMAN.to_owned(), space("listed-claimed")),
    ];
    let claimed = HashSet::from([space("claimed"), space("listed-claimed")]);
    assert_eq!(
        unclaimed(recorded, listed, &claimed),
        [cut_short, job("orphan", DOCKER)]
    );
}

#[test]
fn usage_must_read_running_jobs_apis_and_reads_ended_ones_where_they_answer() {
    let recorded = vec![
        job("running", PODMAN),
        job("ended", DOCKER),
        job("ended-beside", PODMAN),
    ];
    let claimed = HashSet::from([space("running")]);
    assert_eq!(
        container_hosts(recorded, &claimed),
        JobContainerHosts {
            running: std::collections::BTreeSet::from([PODMAN.to_owned()]),
            ended: std::collections::BTreeSet::from([DOCKER.to_owned()]),
        }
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
    (runner.record_container_job(&claim.space_id, DOCKER))
        .await
        .unwrap();
    *runtime.spaces.lock().unwrap() = vec![claim.space_id.clone(), space("orphan")];

    runner.sweep_job_containers(&*fixture.daemon).await;

    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [Runtime::removal(&space("orphan"))]);
    assert!(records::get(&runner.store.state(), &claim.space_id).is_some());
}

#[tokio::test]
async fn a_removal_cut_short_finishes_from_its_record_once_the_containers_are_gone() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let runner = &fixture.runner;
    let ended = space("ended");
    runner.record_container_job(&ended, DOCKER).await.unwrap();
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

#[tokio::test]
async fn a_running_job_s_volumes_are_recorded_before_its_runner_can_delete_its_container() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let runner = &fixture.runner;
    let job = fixture
        .record_claim("claimed", &docker_job(), None, None)
        .await;
    let space = job.space_id.clone();
    runner.record_container_job(&space, DOCKER).await.unwrap();
    *runtime.spaces.lock().unwrap() = vec![space.clone()];

    runner.record_running_job_containers(&*fixture.daemon).await;
    let recorded = records::get(&runner.store.state(), &space).unwrap();
    assert_eq!(recorded.removal, Some(Runtime::removal(&space)));

    // forgejo-runner deleted the container, then was killed before the
    // volume: the job's end still finds the volume by its record.
    runtime.spaces.lock().unwrap().clear();
    runner
        .finish_job_containers(&*fixture.daemon, &job)
        .await
        .unwrap();
    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [Runtime::removal(&space)]);
    assert_eq!(records::get(&runner.store.state(), &space), None);
}

#[tokio::test]
async fn a_stop_records_what_a_job_s_containers_hold_before_it_signals() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let runner = &fixture.runner;
    let job = fixture
        .record_claim("claimed", &docker_job(), None, None)
        .await;
    let space = job.space_id.clone();
    runner.record_container_job(&space, DOCKER).await.unwrap();
    *runtime.spaces.lock().unwrap() = vec![space.clone()];

    (runner.record_stopping_job_containers(&*fixture.daemon, &job)).await;

    let recorded = records::get(&runner.store.state(), &space).unwrap();
    assert_eq!(recorded.removal, Some(Runtime::removal(&space)));
}

fn created(name: &str) -> JobContainerRemoval {
    JobContainerRemoval {
        containers: vec![name.to_owned()],
        volumes: vec![format!("{name}-env")],
        networks: vec![format!("{name}-network")],
    }
}

#[tokio::test]
async fn what_a_job_s_runtime_creates_is_removed_after_the_runner_deleted_its_container() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let runner = &fixture.runner;
    let job = fixture
        .record_claim("claimed", &docker_job(), None, None)
        .await;
    let space = job.space_id.clone();
    runner.record_container_job(&space, DOCKER).await.unwrap();

    // forgejo-runner created the container, deleted it again before any
    // pass listed it, and ended before deleting its volume and network.
    (runner.record_created_job_containers(&space, created("job-7")))
        .await
        .unwrap();
    runner
        .finish_job_containers(&*fixture.daemon, &job)
        .await
        .unwrap();

    let removed = runtime.removed.lock().unwrap().clone();
    assert_eq!(removed, [created("job-7")]);
    assert_eq!(records::get(&runner.store.state(), &space), None);
}

#[tokio::test]
async fn a_job_recorded_without_containers_records_no_creates() {
    let runtime = Runtime::default();
    let fixture = fixture(&runtime).await;
    let recorded = (fixture.runner)
        .record_created_job_containers(&space("host-job"), created("job-7"))
        .await;
    let error = recorded.unwrap_err();
    assert!(
        format!("{error:#}").contains("runs in containers"),
        "{error:#}"
    );
}
