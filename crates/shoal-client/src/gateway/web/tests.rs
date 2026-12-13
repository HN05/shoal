use super::*;
use crate::gateway::tests::{silent_gateway, unanswered};

fn tokens() -> serde_json::Value {
    serde_json::json!({
        "access_token": "access",
        "token_type": "Bearer",
        "expires_in": 900,
        "refresh_token": "renewal",
        "device": "0190a5b1-7c1e-7000-8000-000000000001",
    })
}

#[test]
fn tokens_the_endpoint_answers_are_read() {
    let body = serde_json::to_vec(&tokens()).unwrap();

    let answer = answered(200, &body).unwrap();

    assert_eq!(answer.access_token.expose(), "access");
    assert_eq!(answer.refresh_token.expose(), "renewal");
    assert_eq!(answer.expires_in, 900);
}

#[test]
fn an_invalid_grant_is_the_gateways_refusal_of_the_device() {
    let body = br#"{"error":"invalid_grant","error_description":"its device is gone"}"#;

    let refused = answered(400, body).unwrap_err();

    assert!(
        matches!(&refused, Refused::Grant(reason) if reason == "its device is gone"),
        "{refused:?}"
    );
}

#[test]
fn another_error_fails_without_refusing_the_device() {
    for (status, body) in [
        (
            503,
            &br#"{"error":"server_error","error_description":"down"}"#[..],
        ),
        (502, &b"<html>bad gateway</html>"[..]),
        (200, &b"not json"[..]),
    ] {
        let refused = answered(status, body).unwrap_err();
        assert!(
            matches!(refused, Refused::Failed(_)),
            "{status}: {refused:?}"
        );
    }
}

#[tokio::test]
async fn a_token_endpoint_that_never_answers_fails_the_renewal() {
    let (listener, gateway) = silent_gateway().await;
    let http = shoal_http::Client::new(&shoal_http::Proxies::from_variables(|_| None)).unwrap();
    let renewal = RenewalToken::from("renewal".to_owned());

    let refused = unanswered(listener, Web::new(http).renew(&gateway, &renewal))
        .await
        .unwrap_err();

    let Refused::Failed(error) = refused else {
        panic!("{refused:?}");
    };
    assert!(format!("{error:#}").contains("did not answer"), "{error:#}");
}
