//! Happy's server, reached through the process's HTTP client with the
//! account token only in memory.
use std::time::Duration;

use anyhow::{Context, Result, ensure};
use serde_json::Value;
use shoal_http::{Client, Method, header::CONTENT_TYPE};

const CLIENT_HEADER: (&str, &str) = (
    "X-Happy-Client",
    concat!("shoal/", env!("CARGO_PKG_VERSION")),
);
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);
/// Bounds a response, far above any Happy sends.
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

/// A Happy server and the account token.
pub(super) struct Server {
    url: String,
    token: String,
    http: Client,
}

impl Server {
    pub(crate) fn new(url: String, token: String, http: Client) -> Self {
        Self { url, token, http }
    }

    pub(crate) async fn create_session(&self, body: &Value) -> Result<Value> {
        self.request(Method::POST, "/v1/sessions", Some(body)).await
    }

    /// The JSON `method` on `path` answers with, or null for an empty
    /// answer.
    pub(crate) async fn request(
        &self,
        method: Method,
        path: &str,
        body: Option<&Value>,
    ) -> Result<Value> {
        let failed = || format!("Happy server request {method} {path} failed");
        let mut request = (self.http)
            .request(method.clone(), &format!("{}{path}", self.url))
            .bearer_auth(&self.token)
            .header(CLIENT_HEADER.0, CLIENT_HEADER.1)
            .timeout(REQUEST_TIMEOUT);
        if let Some(body) = body {
            request = request
                .header(CONTENT_TYPE, "application/json")
                .body(serde_json::to_vec(body)?);
        }
        let response =
            (self.http.send(request.build().with_context(failed)?).await).with_context(failed)?;
        let status = response.status();
        let answer = shoal_http::read_body(response, MAX_RESPONSE_BYTES)
            .await
            .with_context(failed)?;
        ensure!(status.is_success(), "{}: {status}", failed());
        if answer.iter().all(u8::is_ascii_whitespace) {
            return Ok(Value::Null);
        }
        serde_json::from_slice(&answer)
            .with_context(|| format!("Happy server returned invalid JSON for {method} {path}"))
    }
}

#[cfg(test)]
mod tests;
