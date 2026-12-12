use std::{future::Future, sync::Arc, time::Duration};

use tokio::{io::AsyncReadExt as _, net::TcpListener, sync::Notify, time::error::Elapsed};

use super::*;

/// A provider that takes each request and never answers it, with the signal
/// it gives once it holds one.
async fn stalled() -> (String, Arc<Notify>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let held = Arc::new(Notify::new());
    let holding = held.clone();
    tokio::spawn(async move {
        let mut streams = Vec::new();
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            streams.push(stream);
            holding.notify_one();
        }
    });
    (format!("http://{address}"), held)
}

/// The gateway's client of a provider that never answers, with the signal
/// that the provider holds a request.
async fn of_stalled() -> (Provider, Arc<Notify>) {
    let (issuer, held) = stalled().await;
    let settings = gateway::Provider {
        issuer: issuer.parse().unwrap(),
        client_id: "shoal".into(),
        client_secret: "secret".to_owned().into(),
    };
    let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
    (Provider::new(http, settings), held)
}

/// What `request` gives within `limit` of a paused clock, which starts once
/// the provider holds it. The connection opens on the real clock first:
/// paused, the idle runtime would skip past the client's connect deadline
/// while the connection waits on the network.
async fn once_held<T>(
    request: impl Future<Output = T>,
    held: &Notify,
    limit: Duration,
) -> Result<T, Elapsed> {
    let mut request = std::pin::pin!(request);
    tokio::select! {
        biased;
        () = held.notified() => {}
        given = &mut request => return Ok(given),
    }
    tokio::time::pause();
    tokio::time::timeout(limit, request).await
}

#[tokio::test]
async fn a_provider_that_never_answers_is_given_up_on() {
    let (provider, held) = of_stalled().await;

    let started = provider.authorization_url("http://gateway/callback", "state", "challenge");
    let refused = once_held(started, &held, ANSWER_TIMEOUT * 10).await;

    let error = refused.expect("the provider was given up on").unwrap_err();
    assert!(format!("{error:#}").contains("did not answer"), "{error:#}");
}

#[tokio::test]
async fn sign_ins_that_wait_on_one_stalled_discovery_give_up_together() {
    let (provider, held) = of_stalled().await;
    let started = (0..4).map(|n| {
        let state = format!("state-{n}");
        let provider = &provider;
        async move {
            let url = provider.authorization_url("http://gateway/callback", &state, "challenge");
            url.await
        }
    });

    let refused = once_held(
        futures_util::future::join_all(started),
        &held,
        ANSWER_TIMEOUT * 2,
    );

    let refused = refused
        .await
        .expect("every sign-in gave up within one timeout");
    assert!(refused.iter().all(Result::is_err), "{refused:?}");
}
