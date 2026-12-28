use super::*;

fn removal(containers: &[&str], volumes: &[&str], networks: &[&str]) -> JobContainerRemoval {
    let owned = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
    JobContainerRemoval {
        containers: owned(containers),
        volumes: owned(volumes),
        networks: owned(networks),
    }
}

#[test]
fn a_merged_removal_deletes_what_either_names_once() {
    let listed = removal(&["c2"], &["job-env", "job"], &["job-network"]);
    let recorded = removal(&["c1"], &["job"], &["job-network"]);
    assert_eq!(
        listed.merged(recorded),
        removal(&["c1", "c2"], &["job", "job-env"], &["job-network"])
    );
}

fn runtime(mode: RuntimeMode) -> Option<JobRuntime> {
    Some(JobRuntime {
        runtime: shoal_protocol::containers::ContainerRuntime::Docker,
        docker_host: "unix:///run/docker.sock".into(),
        mode,
    })
}

#[test]
fn only_a_rootless_runtime_on_linux_runs_a_workspace_s_containers() {
    let rootless = runtime(RuntimeMode::Rootless);
    assert_eq!(workspace_containers("linux", rootless.as_ref()), Ok(()));
    assert_eq!(
        workspace_containers("macos", rootless.as_ref()),
        Err(NoWorkspaceContainers::NotLinux)
    );
    assert_eq!(
        workspace_containers("linux", runtime(RuntimeMode::Rootful).as_ref()),
        Err(NoWorkspaceContainers::Rootful)
    );
    assert_eq!(
        workspace_containers("linux", None),
        Err(NoWorkspaceContainers::NoRuntime)
    );
}

#[test]
fn only_the_owners_step_names_what_to_run() {
    let rootful = NoWorkspaceContainers::Rootful;
    let (reason, step) = (rootful.to_string(), rootful.owner_step().unwrap());
    assert!(!reason.contains("rootless"), "{reason}");
    assert!(step.contains("rootless"), "{step}");
}

#[test]
fn each_runtime_s_cli_talks_to_the_runtime_s_api() {
    let docker = runtime(RuntimeMode::Rootless).unwrap();
    assert_eq!(
        docker.cli_argv(),
        ["docker", "--host", "unix:///run/docker.sock"]
    );
    let podman = JobRuntime {
        runtime: shoal_protocol::containers::ContainerRuntime::Podman,
        ..docker
    };
    assert_eq!(
        podman.cli_argv(),
        ["podman", "--url", "unix:///run/docker.sock"]
    );
}
