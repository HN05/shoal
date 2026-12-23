use shoal_core::test_support::ports::free_port;

use super::*;

#[tokio::test]
async fn a_restarted_server_keeps_its_port_and_secret() {
    let free = |port| std::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok();
    let kept = Endpoint {
        port: free_port(free),
        secret: Secret::generate(),
    };
    let (listener, first) = bind(Some(kept.clone())).await.unwrap();
    assert_eq!(first, kept);
    drop(listener);
    let (_listener, second) = bind(Some(kept.clone())).await.unwrap();
    assert_eq!(second, kept);
}

#[tokio::test]
async fn a_taken_port_moves_the_server_and_keeps_the_secret() {
    let (taken, first) = bind(None).await.unwrap();
    assert_eq!(taken.local_addr().unwrap().port(), first.port);
    let (_listener, second) = bind(Some(first.clone())).await.unwrap();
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
