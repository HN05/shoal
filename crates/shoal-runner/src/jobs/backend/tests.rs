use super::*;

fn labels(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

#[test]
fn a_job_that_asks_for_docker_runs_in_the_runtime_s_containers() {
    let host = Some("unix:///run/docker.sock".to_owned());
    assert_eq!(
        job_backend(&labels(&["docker"]), host.clone()).unwrap(),
        Backend::Container {
            docker_host: "unix:///run/docker.sock".into()
        }
    );
    assert_eq!(
        job_backend(&labels(&["shoal", "linux"]), host).unwrap(),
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
