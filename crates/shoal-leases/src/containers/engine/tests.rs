use super::*;
use shoal_core::host_readings::HostReadings;

fn options(options: &[&str]) -> Vec<String> {
    options.iter().map(|option| (*option).to_owned()).collect()
}

#[test]
fn a_runtime_that_lists_rootless_runs_rootless() {
    let docker = options(&[
        "name=seccomp,profile=builtin",
        "name=rootless",
        "name=cgroupns",
    ]);
    assert_eq!(mode_of(&docker), RuntimeMode::Rootless);
    let rootful = options(&["name=seccomp,profile=builtin", "name=cgroupns"]);
    assert_eq!(mode_of(&rootful), RuntimeMode::Rootful);
    assert_eq!(mode_of(&[]), RuntimeMode::Rootful);
}

fn docker_at(path: &std::path::Path) -> Environment {
    let host = format!("unix://{}", path.display());
    [("DOCKER_HOST", host.as_str())].into_iter().collect()
}

#[tokio::test(start_paused = true)]
async fn a_socket_that_accepts_but_never_answers_is_silent() {
    let root = tempfile::tempdir().unwrap();
    let socket = root.path().join("podman.sock");
    let listener = tokio::net::UnixListener::bind(&socket).unwrap();
    let held = tokio::spawn(async move {
        let mut accepted = Vec::new();
        while let Ok((stream, _)) = listener.accept().await {
            accepted.push(stream);
        }
    });
    let reach = Engine::reach(
        ContainerRuntime::Docker,
        &docker_at(&socket),
        &HostReadings::fixed(),
    )
    .await;
    assert!(matches!(reach, Reach::Silent));
    held.abort();
}

#[tokio::test]
async fn a_socket_nothing_listens_on_or_none_at_all_is_absent() {
    let root = tempfile::tempdir().unwrap();
    let stale = root.path().join("docker.sock");
    // The socket file stays once its listener goes, as a crashed daemon's.
    drop(std::os::unix::net::UnixListener::bind(&stale).unwrap());
    let reach = Engine::reach(
        ContainerRuntime::Docker,
        &docker_at(&stale),
        &HostReadings::fixed(),
    )
    .await;
    assert!(matches!(reach, Reach::Absent));
    let missing = root.path().join("missing.sock");
    let reach = Engine::reach(
        ContainerRuntime::Docker,
        &docker_at(&missing),
        &HostReadings::fixed(),
    )
    .await;
    assert!(matches!(reach, Reach::Absent));
}
