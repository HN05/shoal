use super::*;

fn labels(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

#[test]
fn a_job_that_asks_for_docker_runs_in_the_runtime_s_containers() {
    let runtime = JobRuntime {
        runtime: shoal_protocol::containers::ContainerRuntime::Podman,
        docker_host: "unix:///run/podman.sock".to_owned(),
    };
    assert_eq!(
        job_backend(&labels(&["docker"]), Some(runtime.clone())).unwrap(),
        Backend::Container(runtime.clone())
    );
    assert_eq!(
        job_backend(&labels(&["shoal", "linux"]), Some(runtime)).unwrap(),
        Backend::Host
    );
}

#[test]
fn a_container_job_without_a_runtime_is_refused() {
    let refused = job_backend(&labels(&["docker"]), None).unwrap_err();
    assert!(
        format!("{refused:#}").contains("no container runtime"),
        "{refused:#}"
    );
}
