use super::*;

fn environment<const N: usize>(variables: [(&str, &str); N]) -> Environment {
    variables.into_iter().collect()
}

const CONFIG: &str = r#"{"auths": {}, "currentContext": "desktop-linux"}"#;

#[test]
fn docker_host_wins_over_every_context() {
    let set = environment([
        ("DOCKER_HOST", "ssh://me@far"),
        ("DOCKER_CONTEXT", "colima"),
    ]);
    assert_eq!(
        docker_host(&set, Some(CONFIG)),
        DockerHost::Url("ssh://me@far".into())
    );
}

#[test]
fn docker_context_wins_over_the_configs_current_context() {
    let set = environment([("DOCKER_HOST", ""), ("DOCKER_CONTEXT", "colima")]);
    assert_eq!(
        docker_host(&set, Some(CONFIG)),
        DockerHost::Context("colima".into())
    );
    assert_eq!(
        docker_host(&environment([]), Some(CONFIG)),
        DockerHost::Context("desktop-linux".into())
    );
}

#[test]
fn the_default_context_is_the_default_socket() {
    let default = DockerHost::Url("unix:///var/run/docker.sock".into());
    assert_eq!(docker_host(&environment([]), None), default);
    let named = environment([("DOCKER_CONTEXT", "default")]);
    assert_eq!(docker_host(&named, Some(CONFIG)), default);
    let unset = r#"{"currentContext": ""}"#;
    assert_eq!(docker_host(&environment([]), Some(unset)), default);
    assert_eq!(docker_host(&environment([]), Some("not json")), default);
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

#[tokio::test]
async fn a_context_names_its_socket_in_its_meta_file() {
    let config = tempfile::tempdir().unwrap();
    std::fs::write(config.path().join("config.json"), CONFIG).unwrap();
    // The directory the Docker CLI makes for `desktop-linux`.
    let meta = (config.path())
        .join("contexts/meta/fe9c6bd7a66301f49ca9b6a70b217107cd1284598bfc254700c989b916da791e");
    std::fs::create_dir_all(&meta).unwrap();
    let host = r#"{"Name": "desktop-linux", "Metadata": {"Description": "Docker Desktop"},
        "Endpoints": {"docker": {"Host": "unix:///Users/me/.docker/run/docker.sock",
                                 "SkipTLSVerify": false}}}"#;
    std::fs::write(meta.join("meta.json"), host).unwrap();
    let set = environment([("DOCKER_CONFIG", config.path().to_str().unwrap())]);
    assert_eq!(
        candidates(ContainerRuntime::Docker, &set).await,
        [PathBuf::from("/Users/me/.docker/run/docker.sock")]
    );
    let remote = r#"{"Name": "far", "Endpoints": {"docker": {"Host": "ssh://me@far"}}}"#;
    std::fs::write(meta.join("meta.json"), remote).unwrap();
    assert_eq!(
        candidates(ContainerRuntime::Docker, &set).await,
        Vec::<PathBuf>::new()
    );
}

#[tokio::test]
async fn a_context_without_its_meta_file_names_no_socket() {
    let set = environment([("DOCKER_CONTEXT", "gone"), ("HOME", "/nonexistent")]);
    assert_eq!(
        candidates(ContainerRuntime::Docker, &set).await,
        Vec::<PathBuf>::new()
    );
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

#[cfg(not(target_os = "macos"))]
#[test]
fn podman_on_linux_serves_this_user_on_their_runtime_directory() {
    let set = environment([("XDG_RUNTIME_DIR", "/run/user/1000")]);
    assert_eq!(
        podman(&set),
        [PathBuf::from("/run/user/1000/podman/podman.sock")]
    );
    assert_eq!(podman(&environment([])), Vec::<PathBuf>::new());
}

#[cfg(target_os = "macos")]
#[test]
fn podman_on_macos_serves_its_default_machine() {
    let set = environment([("TMPDIR", "/var/folders/x/T/"), ("HOME", "/Users/me")]);
    assert_eq!(
        podman(&set),
        [
            PathBuf::from("/var/folders/x/T/podman/podman-machine-default-api.sock"),
            PathBuf::from(
                "/Users/me/.local/share/containers/podman/machine/podman-machine-default/podman.sock"
            ),
            PathBuf::from("/Users/me/.local/share/containers/podman/machine/qemu/podman.sock"),
        ]
    );
}
