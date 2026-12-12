use super::*;
use shoal_daemon_base::containers::RuntimeMode;
use shoal_protocol::containers::ContainerRuntime;

const DOCKER_HOST: &str = "unix:///run/docker.sock";

fn labels(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|label| (*label).to_owned()).collect()
}

fn runtime(mode: RuntimeMode) -> Option<JobRuntime> {
    Some(JobRuntime {
        runtime: ContainerRuntime::Docker,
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

#[test]
fn only_an_enabled_runner_whose_labels_take_shoal_and_docker_runs_a_workspace_s_containers() {
    let forge = ForgeRepo::on(
        shoal_forge_types::backends::ForgeKind::Forgejo,
        "forge.example".into(),
        "team/repo",
        "https",
    )
    .unwrap();
    let runner = |names: &[&str], workspace_containers| RunnerLabels {
        names: labels(names),
        workspace_containers,
    };
    let enabled = settings(true);
    assert!(takes_workspace_container_jobs(
        &forge,
        &enabled,
        &runner(&["shoal", "linux", "docker"], true)
    ));
    // `runner.labels` that leave `docker` out.
    assert!(!takes_workspace_container_jobs(
        &forge,
        &enabled,
        &runner(&["shoal", "linux"], true)
    ));
    // A machine whose runtime runs no workspace's containers.
    assert!(!takes_workspace_container_jobs(
        &forge,
        &enabled,
        &runner(&["shoal", "linux", "docker"], false)
    ));
    // A runner turned off whose registration the forge still keeps.
    assert!(!takes_workspace_container_jobs(
        &forge,
        &settings(false),
        &runner(&["shoal", "linux", "docker"], true)
    ));
}

fn settings(enabled: bool) -> RunnerSettings {
    RunnerSettings {
        enabled,
        labels: labels(&["shoal", "linux", "docker"]),
        permit: None,
        default_image: "node:lts".into(),
    }
}
