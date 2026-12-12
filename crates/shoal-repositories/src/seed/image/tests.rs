use super::*;
use shoal_daemon_base::containers::RuntimeMode;
use shoal_protocol::containers::ContainerRuntime;

fn runtime(mode: RuntimeMode) -> Option<JobRuntime> {
    Some(JobRuntime {
        runtime: ContainerRuntime::Podman,
        docker_host: "unix:///run/user/1000/podman/podman.sock".into(),
        mode,
    })
}

#[test]
fn a_seed_builds_in_its_image_where_the_machine_runs_shoal_docker_jobs() {
    let rootless = runtime(RuntimeMode::Rootless);
    let built = image_runtime(Some("rust:1.85"), true, "linux", rootless.clone());
    assert_eq!(built, Some(("rust:1.85", rootless.clone().unwrap())));
}

#[test]
fn a_seed_builds_on_the_host_where_the_machine_runs_no_shoal_docker_jobs() {
    let rootless = runtime(RuntimeMode::Rootless);
    let image = Some("rust:1.85");
    assert_eq!(image_runtime(None, true, "linux", rootless.clone()), None);
    assert_eq!(image_runtime(image, false, "linux", rootless.clone()), None);
    assert_eq!(image_runtime(image, true, "macos", rootless), None);
    let rootful = runtime(RuntimeMode::Rootful);
    assert_eq!(image_runtime(image, true, "linux", rootful), None);
    assert_eq!(image_runtime(image, true, "linux", None), None);
}

#[test]
fn an_image_is_pulled_again_once_its_interval_passed() {
    let now = Instant::now() + 2 * PULL_INTERVAL;
    assert!(pull_due(None, now));
    assert!(!pull_due(Some(now - PULL_INTERVAL / 2), now));
    assert!(pull_due(Some(now - PULL_INTERVAL), now));
}
