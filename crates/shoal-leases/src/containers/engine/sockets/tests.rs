use super::*;

fn environment<const N: usize>(variables: [(&str, &str); N]) -> Environment {
    variables.into_iter().collect()
}

#[test]
fn only_a_unix_host_names_a_socket() {
    assert_eq!(
        unix_socket("unix:///run/user/1000/docker.sock"),
        Some(PathBuf::from("/run/user/1000/docker.sock"))
    );
    assert_eq!(unix_socket("tcp://127.0.0.1:2375"), None);
    assert_eq!(unix_socket("ssh://me@far"), None);
    assert_eq!(unix_socket("unix://"), None);
}

#[test]
fn podman_takes_its_host_unless_a_connection_names_one() {
    let host = environment([("CONTAINER_HOST", "unix:///tmp/podman.sock")]);
    assert_eq!(podman(&host), [PathBuf::from("/tmp/podman.sock")]);
    let remote = environment([("CONTAINER_HOST", "ssh://core@localhost:2222")]);
    assert_eq!(podman(&remote), Vec::<PathBuf>::new());
    let connection = environment([
        ("CONTAINER_CONNECTION", "work"),
        ("XDG_RUNTIME_DIR", "/run/user/1000"),
    ]);
    assert_eq!(podman(&connection), Vec::<PathBuf>::new());
}

#[test]
fn podman_on_linux_serves_this_user_on_their_runtime_directory() {
    let set = environment([("XDG_RUNTIME_DIR", "/run/user/1000")]);
    assert_eq!(
        podman(&set),
        [PathBuf::from("/run/user/1000/podman/podman.sock")]
    );
    assert_eq!(podman(&environment([])), Vec::<PathBuf>::new());
}

#[tokio::test]
async fn docker_takes_its_host_else_the_default_socket() {
    let set = environment([("DOCKER_HOST", "unix:///run/user/1000/docker.sock")]);
    assert_eq!(
        candidates(ContainerRuntime::Docker, &set).await,
        [PathBuf::from("/run/user/1000/docker.sock")]
    );
    let remote = environment([("DOCKER_HOST", "ssh://me@far")]);
    assert_eq!(
        candidates(ContainerRuntime::Docker, &remote).await,
        Vec::<PathBuf>::new()
    );
    assert_eq!(
        candidates(ContainerRuntime::Docker, &environment([])).await,
        [PathBuf::from("/var/run/docker.sock")]
    );
}
