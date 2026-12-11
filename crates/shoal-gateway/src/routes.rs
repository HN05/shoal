//! Which part of the gateway answers each request.
use std::{collections::HashMap, sync::Arc};

use http_body_util::{BodyExt as _, Limited};
use hyper::{
    HeaderMap, Method, Request, StatusCode,
    body::Incoming,
    header::{self, HeaderValue},
};
use hyper_util::rt::TokioIo;
use shoal_protocol::gateway::{WebUrl, paths};
use tokio::sync::OwnedSemaphorePermit;
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{handshake::derive_accept_key, protocol::Role},
};

use crate::{
    Gateway, cors, relay,
    responses::{self, Answer},
};

/// The most bytes of a form the gateway reads.
const MOST_FORM_BYTES: usize = 16 * 1024;

/// How long a client has to send a form's body once its headers arrived.
const BODY_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);

/// The answer to `request`, holding `permit` through the relay an upgrade
/// carries.
pub(crate) async fn respond(
    gateway: Arc<Gateway>,
    request: Request<Incoming>,
    permit: Arc<OwnedSemaphorePermit>,
) -> Answer {
    let path = routed(&gateway.settings.url, request.uri().path()).to_owned();
    match (request.method().clone(), path.as_str()) {
        (Method::GET, paths::AUTHORIZE) => gateway.authorize(&query(&request)).await,
        (Method::GET, paths::CALLBACK) => gateway.returned(&query(&request)).await,
        (Method::POST, paths::APPROVE) => match form(request).await {
            Ok(form) => gateway.decided(&form).await,
            Err(refused) => refused,
        },
        (_, paths::TOKEN) => token(&gateway, request).await,
        (Method::GET, paths::RELAY) => upgrade(gateway, request, permit).await,
        _ => responses::status(StatusCode::NOT_FOUND),
    }
}

/// `path` without the path of the gateway's public `url`, which a proxy in
/// front of it may pass on.
fn routed<'a>(url: &WebUrl, path: &'a str) -> &'a str {
    let prefix = &url.as_str()[url.origin().len()..];
    (path.strip_prefix(prefix))
        .filter(|rest| rest.starts_with('/'))
        .unwrap_or(path)
}

/// The token endpoint's answer, which an approved client's page may read.
async fn token(gateway: &Gateway, request: Request<Incoming>) -> Answer {
    let origin = match gateway.origin(request.headers()).await {
        Ok(origin) => origin,
        Err(refused) => return refused,
    };
    match *request.method() {
        Method::OPTIONS => cors::preflight(&origin),
        Method::POST => match form(request).await {
            Ok(form) => cors::allowed(gateway.tokens(&form).await, &origin),
            Err(refused) => cors::allowed(refused, &origin),
        },
        _ => responses::status(StatusCode::METHOD_NOT_ALLOWED),
    }
}

/// The WebSocket upgrade of a relayed connection, which a task then
/// carries, refused for a page of a client nobody approved.
async fn upgrade(
    gateway: Arc<Gateway>,
    request: Request<Incoming>,
    permit: Arc<OwnedSemaphorePermit>,
) -> Answer {
    if let Err(refused) = gateway.origin(request.headers()).await {
        return refused;
    }
    let Some(key) = websocket_key(request.headers()) else {
        return responses::status(StatusCode::BAD_REQUEST);
    };
    tokio::spawn(relay_upgraded(gateway, request, permit));
    switching_protocols(&key)
}

/// The key of a WebSocket upgrade, none for a request that asks for none.
fn websocket_key(headers: &HeaderMap) -> Option<HeaderValue> {
    let upgrades = (headers.get(header::UPGRADE))
        .is_some_and(|upgrade| upgrade.as_bytes().eq_ignore_ascii_case(b"websocket"));
    upgrades
        .then(|| headers.get(header::SEC_WEBSOCKET_KEY).cloned())
        .flatten()
}

/// Relay the connection `request`'s upgrade carries, holding `permit`
/// until it ends.
async fn relay_upgraded(
    gateway: Arc<Gateway>,
    request: Request<Incoming>,
    permit: Arc<OwnedSemaphorePermit>,
) {
    match hyper::upgrade::on(request).await {
        Ok(upgraded) => {
            let io = TokioIo::new(upgraded);
            let socket =
                WebSocketStream::from_raw_socket(io, Role::Server, Some(relay::limits())).await;
            gateway.relay(socket).await;
        }
        Err(error) => crate::log(&format!("a WebSocket upgrade failed: {error}")),
    }
    drop(permit);
}

/// The answer that switches the connection whose upgrade has `key` to a
/// WebSocket.
fn switching_protocols(key: &HeaderValue) -> Answer {
    let mut response = responses::status(StatusCode::SWITCHING_PROTOCOLS);
    let headers = response.headers_mut();
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    let accept = derive_accept_key(key.as_bytes());
    headers.insert(
        header::SEC_WEBSOCKET_ACCEPT,
        HeaderValue::from_str(&accept).expect("base64 is a valid header value"),
    );
    response
}

fn query(request: &Request<Incoming>) -> HashMap<String, String> {
    let query = request.uri().query().unwrap_or_default();
    url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

/// The form `request` posts, refused for another type, a body too long, or
/// one that does not arrive within [`BODY_TIMEOUT`], which would hold its
/// connection's place.
async fn form<B>(request: Request<B>) -> Result<HashMap<String, String>, Answer>
where
    B: hyper::body::Body,
    B::Error: Into<Box<dyn std::error::Error + Send + Sync>>,
{
    let is_form = (request.headers().get(header::CONTENT_TYPE))
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/x-www-form-urlencoded"));
    if !is_form {
        return Err(responses::status(StatusCode::UNSUPPORTED_MEDIA_TYPE));
    }
    let body = Limited::new(request.into_body(), MOST_FORM_BYTES).collect();
    let bytes = match tokio::time::timeout(BODY_TIMEOUT, body).await {
        Ok(Ok(collected)) => collected.to_bytes(),
        Ok(Err(_)) => return Err(responses::status(StatusCode::PAYLOAD_TOO_LARGE)),
        Err(_) => return Err(responses::status(StatusCode::REQUEST_TIMEOUT)),
    };
    Ok(url::form_urlencoded::parse(&bytes).into_owned().collect())
}

#[cfg(test)]
mod tests;
