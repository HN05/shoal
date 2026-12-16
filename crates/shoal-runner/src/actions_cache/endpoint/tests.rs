use super::*;

#[tokio::test]
async fn a_restarted_server_keeps_its_port_and_secret() {
    let state = tempfile::tempdir().unwrap();
    let (listener, first) = bind(state.path()).await.unwrap();
    assert_eq!(listener.local_addr().unwrap().port(), first.port);
    drop(listener);
    let (_listener, second) = bind(state.path()).await.unwrap();
    assert_eq!(second, first);
}

#[tokio::test]
async fn a_taken_port_moves_the_server_and_keeps_the_secret() {
    let state = tempfile::tempdir().unwrap();
    let (taken, first) = bind(state.path()).await.unwrap();
    let (_listener, second) = bind(state.path()).await.unwrap();
    assert_ne!(second.port, first.port);
    assert_eq!(second.secret, first.secret);
    drop(taken);
}

#[test]
fn the_secret_is_never_printed() {
    let endpoint = Endpoint {
        port: 1,
        secret: Secret("hidden".into()),
    };
    let printed = format!("{endpoint:?}");
    assert!(!printed.contains("hidden"), "{printed}");
}
