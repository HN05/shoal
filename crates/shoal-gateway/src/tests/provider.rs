//! A stand-in OpenID Connect provider, which signs in whoever its account
//! names without asking.
use std::{
    collections::HashMap,
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
};

use http_body_util::{BodyExt as _, Full};
use hyper::{
    Request, Response, StatusCode, body::Bytes, body::Incoming, header, service::service_fn,
};
use hyper_util::rt::TokioIo;
use tokio::net::TcpListener;

use crate::random;

pub(super) const CLIENT_ID: &str = "shoal-gateway";
pub(super) const CLIENT_SECRET: &str = "provider-secret";

/// The provider, which signs in as the account it started with.
pub(super) struct StandIn {
    pub(super) issuer: String,
}

#[derive(Default)]
struct Codes(Mutex<HashMap<String, String>>);

impl StandIn {
    pub(super) async fn start(account: &str) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let served: Arc<str> = account.into();
        let codes = Arc::new(Codes::default());
        tokio::spawn(async move {
            loop {
                let (stream, _) = listener.accept().await.unwrap();
                let (account, codes) = (served.clone(), codes.clone());
                let service = service_fn(move |request| {
                    let (account, codes) = (account.clone(), codes.clone());
                    async move { Ok::<_, Infallible>(answer(address, &account, &codes, request).await) }
                });
                tokio::spawn(async move {
                    let io = TokioIo::new(stream);
                    let _ = hyper::server::conn::http1::Builder::new()
                        .serve_connection(io, service)
                        .await;
                });
            }
        });
        Self {
            issuer: format!("http://{address}"),
        }
    }
}

async fn answer(
    address: SocketAddr,
    account: &str,
    codes: &Codes,
    request: Request<Incoming>,
) -> Response<Full<Bytes>> {
    let issuer = format!("http://{address}");
    let query: HashMap<String, String> =
        url::form_urlencoded::parse(request.uri().query().unwrap_or_default().as_bytes())
            .into_owned()
            .collect();
    match request.uri().path() {
        "/.well-known/openid-configuration" => json(&serde_json::json!({
            "issuer": issuer,
            "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"),
            "userinfo_endpoint": format!("{issuer}/userinfo"),
        })),
        "/authorize" => {
            assert_eq!(query["client_id"], CLIENT_ID);
            let code = random::token().unwrap();
            codes
                .0
                .lock()
                .unwrap()
                .insert(code.clone(), query["code_challenge"].clone());
            let mut back = url::Url::parse(&query["redirect_uri"]).unwrap();
            back.query_pairs_mut()
                .append_pair("code", &code)
                .append_pair("state", &query["state"]);
            let mut response = Response::new(Full::default());
            *response.status_mut() = StatusCode::FOUND;
            let location = header::HeaderValue::from_str(back.as_str()).unwrap();
            response.headers_mut().insert(header::LOCATION, location);
            response
        }
        "/token" => {
            let basic = request.headers()[header::AUTHORIZATION]
                .to_str()
                .unwrap()
                .to_owned();
            let body = request.into_body().collect().await.unwrap().to_bytes();
            let form: HashMap<String, String> =
                url::form_urlencoded::parse(&body).into_owned().collect();
            let expected = base64::Engine::encode(
                &base64::engine::general_purpose::STANDARD,
                format!("{CLIENT_ID}:{CLIENT_SECRET}"),
            );
            assert_eq!(basic, format!("Basic {expected}"));
            let challenge = codes.0.lock().unwrap().remove(&form["code"]);
            assert_eq!(
                challenge,
                Some(shoal_protocol::gateway::pkce_challenge(
                    &form["code_verifier"]
                ))
            );
            json(&serde_json::json!({"access_token": "provider-access", "token_type": "Bearer"}))
        }
        "/userinfo" => json(&serde_json::json!({"sub": "1", "preferred_username": account})),
        path => panic!("the stand-in provider has no {path}"),
    }
}

fn json(value: &serde_json::Value) -> Response<Full<Bytes>> {
    Response::new(Full::new(Bytes::from(value.to_string())))
}
