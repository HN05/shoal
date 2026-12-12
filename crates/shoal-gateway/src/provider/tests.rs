use tokio::{io::AsyncReadExt as _, net::TcpListener};

use super::*;

/// A provider that takes each request and never answers it.
async fn stalled() -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let mut held = Vec::new();
        loop {
            let (mut stream, _) = listener.accept().await.unwrap();
            let mut request = [0u8; 1024];
            let _ = stream.read(&mut request).await;
            held.push(stream);
        }
    });
    format!("http://{address}")
}

/// The gateway's client of a provider that never answers.
async fn of_stalled() -> Provider {
    let settings = gateway::Provider {
        issuer: stalled().await.parse().unwrap(),
        client_id: "shoal".into(),
        client_secret: "secret".to_owned().into(),
    };
    let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
    Provider::new(http, settings)
}

#[tokio::test(start_paused = true)]
async fn a_provider_that_never_answers_is_given_up_on() {
    let provider = of_stalled().await;

    let started = provider.authorization_url("http://gateway/callback", "state", "challenge");
    let refused = tokio::time::timeout(ANSWER_TIMEOUT * 10, started).await;

    let error = refused.expect("the provider was given up on").unwrap_err();
    assert!(format!("{error:#}").contains("did not answer"), "{error:#}");
}

#[tokio::test(start_paused = true)]
async fn sign_ins_that_wait_on_one_stalled_discovery_give_up_together() {
    let provider = of_stalled().await;
    let started = (0..4).map(|n| {
        let state = format!("state-{n}");
        let provider = &provider;
        async move {
            let url = provider.authorization_url("http://gateway/callback", &state, "challenge");
            url.await
        }
    });

    let refused = tokio::time::timeout(ANSWER_TIMEOUT * 2, futures_util::future::join_all(started));

    let refused = refused
        .await
        .expect("every sign-in gave up within one timeout");
    assert!(refused.iter().all(Result::is_err), "{refused:?}");
}
