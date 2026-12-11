//! Which part of the gateway answers each request.
use std::{collections::HashMap, sync::Arc};

use http_body_util::{BodyExt as _, Limited};
use hyper::{
    Method, Request, StatusCode,
    body::Incoming,
    header,
};
use shoal_protocol::gateway::{WebUrl, paths};

use crate::{
    Gateway, cors,
    responses::{self, Answer},
};

/// The most bytes of a form the gateway reads.
const MOST_FORM_BYTES: usize = 16 * 1024;

/// The answer to `request`.
pub(crate) async fn respond(gateway: Arc<Gateway>, request: Request<Incoming>) -> Answer {
    let path = routed(&gateway.settings.url, request.uri().path()).to_owned();
    match (request.method().clone(), path.as_str()) {
        (Method::GET, paths::AUTHORIZE) => gateway.authorize(&query(&request)).await,
        (Method::GET, paths::CALLBACK) => gateway.returned(&query(&request)).await,
        (Method::POST, paths::APPROVE) => match form(request).await {
            Ok(form) => gateway.decided(&form).await,
            Err(refused) => refused,
        },
        (_, paths::TOKEN) => token(&gateway, request).await,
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

fn query(request: &Request<Incoming>) -> HashMap<String, String> {
    let query = request.uri().query().unwrap_or_default();
    url::form_urlencoded::parse(query.as_bytes())
        .into_owned()
        .collect()
}

/// The form `request` posts, refused for another type or a body too long.
async fn form(request: Request<Incoming>) -> Result<HashMap<String, String>, Answer> {
    let is_form = (request.headers().get(header::CONTENT_TYPE))
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.starts_with("application/x-www-form-urlencoded"));
    if !is_form {
        return Err(responses::status(StatusCode::UNSUPPORTED_MEDIA_TYPE));
    }
    let body = Limited::new(request.into_body(), MOST_FORM_BYTES);
    let bytes = match body.collect().await {
        Ok(collected) => collected.to_bytes(),
        Err(_) => return Err(responses::status(StatusCode::PAYLOAD_TOO_LARGE)),
    };
    Ok(url::form_urlencoded::parse(&bytes).into_owned().collect())
}

#[cfg(test)]
mod tests;
