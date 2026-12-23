use shoal_core::test_support::ports::free_port;

use crate::support::{
    fixture::{Base, HOST_INDEPENDENT, home},
    wait::{wait_for, wait_until},
};

use std::{
    fs,
    io::{Read as _, Write as _},
    net::{SocketAddr, TcpListener, TcpStream},
    path::Path,
    process::Command,
};

fn config(listen: SocketAddr) -> String {
    format!(
        "[machine.gateway]\nenabled = true\nlisten = \"{listen}\"\naccounts = [\"HN05\"]\n\n\
         [machine.gateway.provider]\nissuer = \"https://git.example.com\"\n\
         client_id = \"shoal\"\nclient_secret = \"secret\"\n"
    )
}

fn free_address() -> SocketAddr {
    let free = |port| TcpListener::bind(("127.0.0.1", port)).is_ok();
    SocketAddr::from(([127, 0, 0, 1], free_port(free)))
}

/// Whether a gateway answers HTTP at `address`, with its 404 for a path it
/// does not serve.
fn answers(address: SocketAddr) -> bool {
    let Ok(mut stream) = TcpStream::connect(address) else {
        return false;
    };
    let request = "GET /nothing HTTP/1.1\r\nHost: gateway\r\nConnection: close\r\n\r\n";
    let mut answer = String::new();
    stream.write_all(request.as_bytes()).is_ok()
        && stream.read_to_string(&mut answer).is_ok()
        && answer.starts_with("HTTP/1.1 404")
}

/// The ID of the gateway process of the daemon whose home is `root`.
fn gateway_pid(root: &Path) -> Option<String> {
    let pattern = format!("{}.*internal gateway", root.join("state").display());
    let found = Command::new("pgrep")
        .args(["-f", &pattern])
        .output()
        .unwrap();
    let pids = String::from_utf8(found.stdout).unwrap();
    pids.lines().next().map(str::to_owned)
}

#[test]
fn the_daemon_restarts_its_gateway_and_a_reload_moves_it() {
    let first = free_address();
    let fixture = Base::start(home(), &config(first), "repo", &[]);
    wait_until("the gateway answers", || answers(first));

    let killed = wait_for("the gateway's process", || gateway_pid(fixture.root.path()));
    let status = Command::new("kill")
        .args(["-KILL", &killed])
        .status()
        .unwrap();
    assert!(status.success());
    wait_until("the daemon restarts the gateway", || {
        gateway_pid(fixture.root.path()).is_some_and(|pid| pid != killed) && answers(first)
    });

    let second = free_address();
    let file = fixture.root.path().join(".config/shoal/config.toml");
    fs::write(&file, format!("{HOST_INDEPENDENT}{}", config(second))).unwrap();
    fixture.ok(&["config", "reload"]);
    wait_until("the gateway moves", || answers(second) && !answers(first));
}
