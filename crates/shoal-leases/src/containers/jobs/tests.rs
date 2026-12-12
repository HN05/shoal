use serde_json::json;

use super::*;

fn owner() -> ContainerOwner {
    ContainerOwner::of_state(std::path::Path::new("/state"))
}

fn listed(value: serde_json::Value) -> Vec<Listed> {
    serde_json::from_value(value).unwrap()
}

fn ids(containers: &[&Listed]) -> Vec<String> {
    let mut ids: Vec<String> = containers
        .iter()
        .map(|container| container.id.clone())
        .collect();
    ids.sort();
    ids
}

#[test]
fn a_job_holds_the_containers_labelled_with_its_space_and_the_steps_named_after_them() {
    let listed = listed(json!([
        {"Id": "job", "Names": ["/TASK-1_JOB-rust"], "State": "running",
         "Labels": {"shoal.space": "s1", "shoal.daemon": "/state"}},
        {"Id": "service", "Names": ["/TASK-1_JOB-rust_postgres"], "State": "running",
         "Labels": {"shoal.space": "s1", "shoal.daemon": "/state"}},
        {"Id": "step", "Names": ["/TASK-1_JOB-rust_STEP-lint"], "State": "exited"},
        {"Id": "other-daemon", "Names": ["/TASK-2_JOB-rust"],
         "Labels": {"shoal.space": "s1", "shoal.daemon": "/other"}},
        {"Id": "other-step", "Names": ["/TASK-2_JOB-rust_STEP-lint"]},
        {"Id": "unrelated", "Names": ["/TASK-1_JOB-rustfmt"], "Labels": {}},
    ]));
    let jobs = job_containers(&listed, &owner());
    assert_eq!(jobs.len(), 1, "{jobs:?}");
    assert_eq!(
        ids(&jobs[&SpaceId::from("s1".to_owned())]),
        ["job", "service", "step"]
    );
}

#[test]
fn a_removal_deletes_the_named_volumes_and_the_job_s_own_networks() {
    let listed = listed(json!([
        {"Id": "job", "Names": ["/job"],
         "Mounts": [
            {"Type": "volume", "Name": "random"},
            {"Type": "volume", "Name": "random-env"},
            {"Type": "bind", "Source": "/etc"},
         ],
         "NetworkSettings": {"Networks": {"WORKFLOW-random": {}, "bridge": {}}}},
        {"Id": "service", "Names": ["/service"],
         "Mounts": [{"Type": "volume", "Name": "random"}],
         "NetworkSettings": {"Networks": {"WORKFLOW-random": {}}}},
    ]));
    let containers: Vec<&Listed> = listed.iter().collect();
    assert_eq!(
        removal_of(&containers),
        JobContainerRemoval {
            containers: vec!["job".into(), "service".into()],
            volumes: vec!["random".into(), "random-env".into()],
            networks: vec!["WORKFLOW-random".into()],
        }
    );
}

#[test]
fn a_job_s_steps_run_in_the_container_its_services_and_steps_are_named_after() {
    let listed = listed(json!([
        {"Id": "service", "Names": ["/TASK-1_JOB-rust_postgres"], "Image": "postgres:16"},
        {"Id": "job", "Names": ["/TASK-1_JOB-rust"], "Image": "rust:1.85"},
        {"Id": "step", "Names": ["/TASK-1_JOB-rust_STEP-lint"], "Image": "alpine"},
    ]));
    let containers: Vec<&Listed> = listed.iter().collect();
    let job = job_container(&containers).unwrap();
    assert_eq!((job.id.as_str(), job.image.as_str()), ("job", "rust:1.85"));
    assert!(job_container(&[]).is_none());
}
