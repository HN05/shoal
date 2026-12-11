//! Cross-origin requests: the gateway allows the origins of approved
//! clients and no others.
use hyper::{
    HeaderMap, StatusCode,
    header::{self, HeaderValue},
};
use shoal_protocol::devices::ClientId;

use crate::{
    Gateway,
    responses::{self, Answer},
};

/// Where a request came from, as its `Origin` header says.
pub(crate) enum Origin {
    /// No browser sent it, such as a native app.
    Absent,
    /// A page of an approved client.
    Approved(HeaderValue),
}

impl Gateway {
    /// The origin of a request with `headers`, refused for one no approved
    /// client has.
    pub(crate) async fn origin(&self, headers: &HeaderMap) -> Result<Origin, Answer> {
        let Some(origin) = headers.get(header::ORIGIN) else {
            return Ok(Origin::Absent);
        };
        let client = origin
            .to_str()
            .ok()
            .and_then(|text| text.parse::<ClientId>().ok());
        let Some(client @ ClientId::Origin(_)) = client else {
            return Err(responses::status(StatusCode::FORBIDDEN));
        };
        match shoal_client::devices::client(&self.daemon, client).await {
            Ok(Some(_)) => Ok(Origin::Approved(origin.clone())),
            Ok(None) => Err(responses::status(StatusCode::FORBIDDEN)),
            Err(_) => Err(responses::status(StatusCode::SERVICE_UNAVAILABLE)),
        }
    }
}

/// `response` with the headers that let `origin` read it.
pub(crate) fn allowed(mut response: Answer, origin: &Origin) -> Answer {
    let headers = response.headers_mut();
    headers.insert(header::VARY, HeaderValue::from_static("Origin"));
    if let Origin::Approved(origin) = origin {
        headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
    }
    response
}

/// The answer to a preflight from `origin` for a `POST` of a form.
pub(crate) fn preflight(origin: &Origin) -> Answer {
    let mut response = responses::status(StatusCode::NO_CONTENT);
    let headers = response.headers_mut();
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("POST"),
    );
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type"),
    );
    headers.insert(
        header::ACCESS_CONTROL_MAX_AGE,
        HeaderValue::from_static("600"),
    );
    allowed(response, origin)
}
