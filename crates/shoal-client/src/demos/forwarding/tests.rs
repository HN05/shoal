use shoal_daemon::test_daemon::{HANG, TestDaemon};
use shoal_protocol::{
    demos::{DemoUse, Launch, PORT, Preset, Running},
    sessions::{HostName, Origin},
    space_names::SpaceSelector,
};
use tokio::{
    io::{AsyncReadExt as _, AsyncWriteExt as _},
    net::{TcpListener, TcpStream},
};

use crate::{demos, test_daemon::Connect as _};

/// A demo `name` of `preset`, served on `port` when it serves.
fn launch(name: &str, preset: Option<Preset>, port: Option<u16>) -> Launch {
    Launch {
        id: name.into(),
        name: name.into(),
        preset,
        open: None,
        scheme: None,
        viewer_command: None,
        environment: (port.into_iter())
            .map(|port| (PORT.to_owned(), port.to_string()))
            .collect(),
        origin: Origin::created(HostName::Zmx, name.into()),
    }
}

/// The demo `launch`, running in a new workspace of `daemon`.
async fn running(daemon: &TestDaemon, launch: Launch) -> Running {
    let workspace = daemon.workspace("tried").await;
    daemon.run_demo(&workspace, launch).await;
    let space = Some(SpaceSelector::id(&workspace.id));
    let connector = daemon.connector();
    let listed = demos::running(&connector, space, DemoUse::Operate);
    let mut demos = listed.await.unwrap();
    demos.remove(0)
}

/// A port that sends back whatever each connection to it sends.
async fn echo() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    tokio::spawn(async move {
        loop {
            let (mut connection, _) = listener.accept().await.unwrap();
            tokio::spawn(async move {
                let (mut read, mut write) = connection.split();
                let _ = tokio::io::copy(&mut read, &mut write).await;
            });
        }
    });
    port
}

/// What `connection` sends back for `bytes`.
async fn exchange(connection: &mut TcpStream, bytes: &[u8]) -> Vec<u8> {
    connection.write_all(bytes).await.unwrap();
    let mut answer = vec![0; bytes.len()];
    let read = tokio::time::timeout(HANG, connection.read_exact(&mut answer));
    read.await.unwrap().unwrap();
    answer
}

#[tokio::test]
async fn a_forwarded_server_demo_relays_each_connection_until_serving_stops() {
    let daemon = TestDaemon::start().await;
    let demo = running(
        &daemon,
        launch("echo", Some(Preset::Server), Some(echo().await)),
    )
    .await;
    let forward = demos::forward(daemon.connector(), demo).await.unwrap();
    let port = forward.port;
    assert_eq!(forward.location, format!("localhost:{port}"));
    let serving = tokio::spawn(forward.serve(|error| panic!("{error:#}")));
    let mut connection = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    assert_eq!(exchange(&mut connection, b"ping").await, b"ping");

    serving.abort();
    assert!(serving.await.unwrap_err().is_cancelled());
    // The relay ended with the serving, and the port with it.
    let mut rest = Vec::new();
    let read = tokio::time::timeout(HANG, connection.read_to_end(&mut rest));
    assert_eq!(read.await.unwrap().unwrap(), 0);
    assert!(TcpStream::connect(("127.0.0.1", port)).await.is_err());
}

#[tokio::test]
async fn a_terminal_demo_is_not_forwarded() {
    let daemon = TestDaemon::start().await;
    let demo = running(&daemon, launch("shell", None, None)).await;
    let refused = demos::forward(daemon.connector(), demo)
        .await
        .err()
        .unwrap();
    let refused = format!("{refused:#}");
    assert!(refused.contains("terminal demo"), "{refused}");
}
