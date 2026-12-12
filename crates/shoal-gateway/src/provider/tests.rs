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

#[tokio::test(start_paused = true)]
async fn a_provider_that_never_answers_is_given_up_on() {
    let settings = gateway::Provider {
        issuer: stalled().await.parse().unwrap(),
        client_id: "shoal".into(),
        client_secret: "secret".to_owned().into(),
    };
    let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
    let provider = Provider::new(http, settings);

    let started = provider.authorization_url("http://gateway/callback", "state", "challenge");
    let refused = tokio::time::timeout(ANSWER_TIMEOUT * 10, started).await;

    let error = refused.expect("the provider was given up on").unwrap_err();
    assert!(format!("{error:#}").contains("did not answer"), "{error:#}");
}
