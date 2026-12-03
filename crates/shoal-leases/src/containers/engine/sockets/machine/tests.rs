use super::*;

const MACHINE_SOCKET: &str = "/var/folders/x/T/podman/podman-machine-default-api.sock";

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
    let rootless = connections("podman-machine-default");
    assert_eq!(
        sockets_with(Some(&rootless)).await,
        [Path::new(MACHINE_SOCKET)]
    );
    let rootful = connections("podman-machine-default-root");
    assert_eq!(
        sockets_with(Some(&rootful)).await,
        [Path::new(MACHINE_SOCKET)]
    );
}

#[tokio::test]
async fn a_host_only_the_cli_knows_names_no_socket() {
    let none = Vec::<PathBuf>::new();
    assert_eq!(sockets_with(Some(&connections("far"))).await, none);
    assert_eq!(sockets_with(Some("not json")).await, none);
    // Without a default here, `containers.conf` may name one, as Podman 4
    // keeps every connection there.
    assert_eq!(sockets_with(Some(&connections(""))).await, none);
    assert_eq!(sockets_with(Some(r#"{"Farm": {}}"#)).await, none);
    // A connection of the machine's name that Podman did not make for it.
    let renamed = connections("podman-machine-default").replacen(
        r#""IsMachine": true"#,
        r#""IsMachine": false"#,
        1,
    );
    assert_eq!(sockets_with(Some(&renamed)).await, none);
    let bare = r#"{"Connection": {"Default": "podman-machine-default", "Connections": {}}}"#;
    assert_eq!(sockets_with(Some(bare)).await, none);
    assert_eq!(sockets_with(None).await, none);
}
