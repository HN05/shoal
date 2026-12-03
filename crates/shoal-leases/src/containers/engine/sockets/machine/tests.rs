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

/// A machine's config as Podman 5 writes it, running as root or not.
fn machine(rootful: bool) -> String {
    format!(
        r#"{{"ConfigPath": {{"Path": "/Users/me/.config/containers/podman/machine/applehv/podman-machine-default.json"}},
            "HostUser": {{"Modified": false, "Rootful": {rootful}, "UID": 501}},
            "Name": "podman-machine-default", "Resources": {{"CPUs": 4, "Memory": 2048}}}}"#
    )
}

/// The default machine's sockets under a config directory that holds the
/// `connections` and the machine configs of `machines`, each under its
/// provider.
async fn sockets_with(connections: Option<&str>, machines: &[(&str, &str)]) -> Vec<PathBuf> {
    let config = tempfile::tempdir().unwrap();
    let containers = config.path().join("containers");
    std::fs::create_dir(&containers).unwrap();
    if let Some(connections) = connections {
        std::fs::write(containers.join("podman-connections.json"), connections).unwrap();
    }
    for (provider, machine) in machines {
        let dir = containers.join("podman/machine").join(provider);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("podman-machine-default.json"), machine).unwrap();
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
async fn the_machine_serves_the_default_connection_to_its_own_account() {
    let socket = [Path::new(MACHINE_SOCKET)];
    let (rootless_machine, rootful_machine) = (machine(false), machine(true));
    let rootless = connections("podman-machine-default");
    let machines = [("applehv", rootless_machine.as_str())];
    assert_eq!(sockets_with(Some(&rootless), &machines).await, socket);
    let rootful = connections("podman-machine-default-root");
    let machines = [("libkrun", rootful_machine.as_str())];
    assert_eq!(sockets_with(Some(&rootful), &machines).await, socket);
}

#[tokio::test]
async fn a_default_connection_to_the_other_account_names_no_socket() {
    let none = Vec::<PathBuf>::new();
    let (rootless_machine, rootful_machine) = (machine(false), machine(true));
    let rootful = connections("podman-machine-default-root");
    let machines = [("applehv", rootless_machine.as_str())];
    assert_eq!(sockets_with(Some(&rootful), &machines).await, none);
    let rootless = connections("podman-machine-default");
    let machines = [("applehv", rootful_machine.as_str())];
    assert_eq!(sockets_with(Some(&rootless), &machines).await, none);
}

#[tokio::test]
async fn a_host_only_the_cli_knows_names_no_socket() {
    let none = Vec::<PathBuf>::new();
    let rootless = connections("podman-machine-default");
    let machine = machine(false);
    let machines = [("applehv", machine.as_str())];
    assert_eq!(
        sockets_with(Some(&connections("far")), &machines).await,
        none
    );
    assert_eq!(sockets_with(Some("not json"), &machines).await, none);
    // Without a default here, `containers.conf` may name one, as Podman 4
    // keeps every connection there.
    assert_eq!(sockets_with(Some(&connections("")), &machines).await, none);
    assert_eq!(sockets_with(None, &machines).await, none);
    // A connection of the machine's name that Podman did not make for it.
    let renamed = rootless.replacen(r#""IsMachine": true"#, r#""IsMachine": false"#, 1);
    assert_eq!(sockets_with(Some(&renamed), &machines).await, none);
    // Without the machine's config, or with one per provider, its account
    // is unknown.
    assert_eq!(sockets_with(Some(&rootless), &[]).await, none);
    let both = [("applehv", machine.as_str()), ("libkrun", machine.as_str())];
    assert_eq!(sockets_with(Some(&rootless), &both).await, none);
}
