use super::*;

const MACHINE_SOCKETS: [&str; 3] = [
    "/var/folders/x/T/podman/podman-machine-default-api.sock",
    "/Users/me/.local/share/containers/podman/machine/podman-machine-default/podman.sock",
    "/Users/me/.local/share/containers/podman/machine/qemu/podman.sock",
];

/// What Podman 5 writes, with `default` as the default connection.
fn connections(default: &str) -> String {
    format!(
        r#"{{"Connection": {{"Default": "{default}", "Connections": {{
            "podman-machine-default": {{"URI": "ssh://core@127.0.0.1:50000/run/user/501/podman/podman.sock",
                                        "Identity": "/Users/me/.local/share/containers/podman/machine/machine",
                                        "IsMachine": true}},
            "podman-machine-default-root": {{"URI": "ssh://root@127.0.0.1:50000/run/podman/podman.sock",
                                             "IsMachine": true}},
            "far": {{"URI": "ssh://me@far:22/run/user/1000/podman/podman.sock"}}}}}},
          "Farm": {{}}}}"#
    )
}

/// The default machine's sockets under a config directory whose
/// connections are `written`, if any.
async fn sockets_with(written: Option<&str>) -> Vec<PathBuf> {
    let config = tempfile::tempdir().unwrap();
    if let Some(written) = written {
        std::fs::create_dir(config.path().join("containers")).unwrap();
        let file = config.path().join("containers/podman-connections.json");
        std::fs::write(file, written).unwrap();
    }
    let environment: Environment = [
        ("TMPDIR", "/var/folders/x/T/"),
        ("HOME", "/Users/me"),
        ("XDG_CONFIG_HOME", config.path().to_str().unwrap()),
    ]
    .into_iter()
    .collect();
    sockets(&environment).await
}

#[tokio::test]
async fn the_default_machine_serves_while_the_cli_uses_it() {
    let machine = MACHINE_SOCKETS.map(PathBuf::from);
    assert_eq!(sockets_with(None).await, machine);
    let rootless = connections("podman-machine-default");
    assert_eq!(sockets_with(Some(&rootless)).await, machine);
    let rootful = connections("podman-machine-default-root");
    assert_eq!(sockets_with(Some(&rootful)).await, machine);
}

#[tokio::test]
async fn another_default_connection_names_no_socket() {
    let far = connections("far");
    assert_eq!(sockets_with(Some(&far)).await, Vec::<PathBuf>::new());
    assert_eq!(sockets_with(Some("not json")).await, Vec::<PathBuf>::new());
}

#[test]
fn no_default_connection_leaves_the_default_machine() {
    assert!(uses_default_machine(Some(&connections(""))));
    assert!(uses_default_machine(Some(r#"{"Farm": {}}"#)));
}
