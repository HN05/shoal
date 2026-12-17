use super::*;

const DOCKER_HOST: &str = "unix:///run/docker.sock";

fn labels(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

fn runtime(mode: RuntimeMode) -> Option<JobRuntime> {
    Some(JobRuntime {
        docker_host: DOCKER_HOST.into(),
        mode,
    })
}

fn container(reach: Reach) -> Backend {
    Backend::Container {
        docker_host: DOCKER_HOST.into(),
        reach,
    }
}

#[test]
fn a_job_that_asks_for_docker_runs_in_the_runtime_s_containers() {
    let rootful = runtime(RuntimeMode::Rootful);
    assert_eq!(
        job_backend(&labels(&["docker"]), "macos", rootful.clone()).unwrap(),
        container(Reach::Nothing)
    );
    assert_eq!(
        job_backend(&labels(&["shoal", "linux"]), "linux", rootful).unwrap(),
        Backend::Host
    );
}

#[test]
fn a_container_job_without_a_runtime_is_refused() {
    let refused = job_backend(&labels(&["docker"]), "linux", None).unwrap_err();
    assert!(
        format!("{refused:#}").contains("no container runtime"),
        "{refused:#}"
    );
}

#[test]
fn a_workspace_s_containers_reach_it_under_a_rootless_runtime_on_linux() {
    let job = labels(&["shoal", "docker"]);
    assert_eq!(
        job_backend(&job, "linux", runtime(RuntimeMode::Rootless)).unwrap(),
        container(Reach::Workspace)
    );
    let refused = job_backend(&job, "linux", runtime(RuntimeMode::Rootful)).unwrap_err();
    assert!(format!("{refused:#}").contains("as root"), "{refused:#}");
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
fn only_a_container_job_without_shoal_runs_without_a_worktree() {
    let needs_worktree = |job: &[&str]| {
        let backend = job_backend(&labels(job), "linux", runtime(RuntimeMode::Rootless));
        backend.unwrap().needs_worktree()
    };
    assert!(!needs_worktree(&["docker"]));
    assert!(!needs_worktree(&["docker", "linux"]));
    assert!(needs_worktree(&["shoal", "docker"]));
    assert!(needs_worktree(&["shoal"]));
    assert!(needs_worktree(&["linux"]));
}
