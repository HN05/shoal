use serde_json::json;
use shoal_forge::test_support::{Reply, Server as Loopback};

use super::*;

/// A Happy server on a loopback port that answers every request with
/// `reply`, and the client of an account whose token is `secret`.
fn happy(reply: fn() -> Reply) -> (Loopback, Server) {
    let loopback = Loopback::start(move |_| reply());
    let http = Client::new(&Default::default()).expect("a client without proxies builds");
    let url = format!("http://{}", loopback.host);
    (loopback, Server::new(url, "secret".into(), http))
}

#[tokio::test]
async fn a_request_carries_the_token_and_its_body_and_reads_the_answer() -> Result<()> {
    let (loopback, server) = happy(|| (200, Vec::new(), br#"{"session": {"id": "s1"}}"#.to_vec()));
    let answer = server.create_session(&json!({"tag": "t1"})).await?;
    assert_eq!(answer, json!({"session": {"id": "s1"}}));
    let received = loopback.received();
    assert_eq!(received[0].line, "POST /v1/sessions");
    assert_eq!(received[0].header("Authorization"), Some("Bearer secret"));
    assert_eq!(received[0].header("Content-Type"), Some("application/json"));
    assert_eq!(
        serde_json::from_str::<Value>(&received[0].body)?,
        json!({"tag": "t1"})
    );
    Ok(())
}

#[tokio::test]
async fn an_empty_answer_is_null() -> Result<()> {
    let (_loopback, server) = happy(|| (200, Vec::new(), b"\n".to_vec()));
    let answer = server
        .request(Method::DELETE, "/v1/sessions/s1", None)
        .await?;
    assert_eq!(answer, Value::Null);
    Ok(())
}

#[tokio::test]
async fn a_failed_status_fails_the_request() {
    let (_loopback, server) = happy(|| (401, Vec::new(), br#"{"error": "no"}"#.to_vec()));
    let failure = server
        .request(Method::GET, "/v2/sessions/active", None)
        .await;
    let message = format!("{:#}", failure.expect_err("a 401 fails"));
    assert!(message.contains("401"), "{message}");
}
