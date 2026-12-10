//! Sending one request through the HTTP client every forge request shares:
//! its headers and body, the redirects it follows and the bounds on its
//! response.
use anyhow::{Context, Result, bail};
use shoal_http::{
    Client, Failure, Method, RequestBuilder, Url,
    header::{ACCEPT, CONTENT_LENGTH, CONTENT_TYPE, HeaderValue, LOCATION},
    multipart,
};

use crate::transport::{
    api::{Accepts, Excess, Request, Upload, size},
    resend::Transient,
    response::{Fetched, Response},
};

/// The most redirects a request follows.
const MAX_REDIRECTS: usize = 5;

/// The headers that sign a request in, by name; the client never shows
/// their values.
pub(crate) type Signature = Vec<(&'static str, String)>;

/// The response to `request` at `url`, signed in with `signature`.
pub(crate) async fn send(
    client: &Client,
    url: &str,
    signature: Option<Signature>,
    request: &Request,
) -> Result<Response> {
    let fetched = fetch(client, url, signature, request).await?;
    Ok(Response {
        status: fetched.status,
        headers: fetched.headers,
        body: String::from_utf8_lossy(&fetched.body).into_owned(),
        omitted: fetched.omitted,
    })
}

/// The response to `request` at `url`, its body kept as bytes, within the
/// request's timeout across every redirect it follows.
pub(crate) async fn fetch(
    client: &Client,
    url: &str,
    signature: Option<Signature>,
    request: &Request,
) -> Result<Fetched> {
    let timeout = request.timeout();
    // Boxed, so the futures of callers that await many requests stay
    // shallow enough for the compiler to lay them out.
    let followed = Box::pin(follow(client, url, signature, request));
    match tokio::time::timeout(timeout, followed).await {
        Ok(fetched) => fetched,
        Err(_) => Err(Transient::Interrupted(format!(
            "no response within {} seconds",
            timeout.as_secs()
        ))
        .into()),
    }
}

/// Send `request` to `url`, then to where each redirect it may follow
/// points, and return the last response.
async fn follow(
    client: &Client,
    url: &str,
    mut signature: Option<Signature>,
    request: &Request,
) -> Result<Fetched> {
    let mut url = Url::parse(url).with_context(|| format!("invalid URL {url}"))?;
    for _ in 0..=MAX_REDIRECTS {
        let built = build(client, &url, signature.as_ref(), request).await?;
        let response = client.send(built).await.map_err(failed)?;
        let next = match request.redirects {
            true => redirect(&response, &url)?,
            false => None,
        };
        let Some(next) = next else {
            return read(response, request).await;
        };
        // The login is for the host it was given for, never one a
        // redirect names.
        if next.origin() != url.origin() {
            signature = None;
        }
        url = next;
    }
    bail!("the forge redirected more than {MAX_REDIRECTS} times")
}

/// The request `request` sends to `url`.
async fn build(
    client: &Client,
    url: &Url,
    signature: Option<&Signature>,
    request: &Request,
) -> Result<shoal_http::Request> {
    let method =
        Method::from_bytes(request.method.as_str().as_bytes()).context("invalid HTTP method")?;
    let mut builder = (client.request(method, url.as_str())).timeout(request.timeout());
    if let Some(accept) = request.accepts.header() {
        builder = builder.header(ACCEPT, accept);
    }
    for (name, value) in signature.into_iter().flatten() {
        let mut value = HeaderValue::from_str(value).context("invalid login header")?;
        value.set_sensitive(true);
        builder = builder.header(*name, value);
    }
    for condition in &request.conditions {
        let (name, value) = (condition.split_once(':')).context("invalid condition header")?;
        builder = builder.header(name.trim(), value.trim());
    }
    builder = match (&request.upload, &request.body) {
        (Some(upload), _) => with_upload(builder, upload).await?,
        (None, Some(body)) => {
            (builder.header(CONTENT_TYPE, "application/json")).body(body.to_string())
        }
        (None, None) => builder,
    };
    builder.build().context("build the request")
}

/// `builder` sending the file `upload` names: as a multipart form's field,
/// or as the raw body.
async fn with_upload(builder: RequestBuilder, upload: &Upload) -> Result<RequestBuilder> {
    let file = (tokio::fs::File::open(&upload.path).await)
        .with_context(|| format!("open {}", upload.path.display()))?;
    let length = file.metadata().await?.len();
    Ok(match upload.field {
        Some(field) => {
            let name = (upload.path.file_name())
                .map(|name| name.to_string_lossy().into_owned())
                .unwrap_or_default();
            let part = multipart::Part::stream_with_length(file, length)
                .file_name(name)
                .mime_str(upload.content_type)?;
            builder.multipart(multipart::Form::new().part(field, part))
        }
        None => (builder.header(CONTENT_TYPE, upload.content_type))
            .header(CONTENT_LENGTH, length)
            .body(file),
    })
}

/// Where `response`, to a request to `from`, redirects to, if it does. A
/// redirect leads only to HTTP or HTTPS.
fn redirect(response: &shoal_http::Response, from: &Url) -> Result<Option<Url>> {
    if !response.status().is_redirection() {
        return Ok(None);
    }
    let Some(location) = response.headers().get(LOCATION) else {
        return Ok(None);
    };
    let location = location.to_str().context("invalid redirect location")?;
    let next = from.join(location).context("invalid redirect location")?;
    if !matches!(next.scheme(), "http" | "https") {
        bail!("the forge redirected to {next}, which is not HTTP or HTTPS");
    }
    Ok(Some(next))
}

/// The status, headers and body of `response` to `request`, within the
/// request's bound on its body.
async fn read(response: shoal_http::Response, request: &Request) -> Result<Fetched> {
    let status = response.status().as_u16();
    let headers = (response.headers().iter())
        .map(|(name, value)| {
            let value = String::from_utf8_lossy(value.as_bytes()).into_owned();
            (name.as_str().to_owned(), value)
        })
        .collect();
    let (body, omitted) = read_body(response, request)
        .await
        .map_err(|failure| match failure {
            Failure::TooLarge(bound) => oversized(bound, request.accepts),
            failure => failed(failure),
        })?;
    Ok(Fetched {
        status,
        headers,
        body,
        omitted,
    })
}

/// The body of `response` within `request`'s bound, and the bytes of its
/// start the bound left out.
async fn read_body(
    response: shoal_http::Response,
    request: &Request,
) -> Result<(Vec<u8>, u64), Failure> {
    match request.excess {
        Excess::Refused => {
            (shoal_http::read_body(response, request.max_bytes).await).map(|body| (body, 0))
        }
        Excess::StartLeftOut => shoal_http::read_body_tail(response, request.max_bytes).await,
    }
}

/// The failure of a response longer than `bound` bytes.
fn oversized(bound: usize, accepts: Accepts) -> anyhow::Error {
    match accepts {
        Accepts::Json => anyhow::anyhow!(
            "the response is larger than {}; request fewer items, such as with a smaller page",
            size(bound)
        ),
        Accepts::Text | Accepts::Media(_) => {
            anyhow::anyhow!("the response is larger than {}", size(bound))
        }
        Accepts::File => anyhow::anyhow!("the file is larger than {}", size(bound)),
    }
}

/// The error a request that got no response fails with, marked when
/// sending it again may pass.
fn failed(failure: Failure) -> anyhow::Error {
    match failure {
        Failure::Unsent(message) => Transient::Unsent(message).into(),
        Failure::Interrupted(message) => Transient::Interrupted(message).into(),
        // A hold refuses every attempt until it ends, so no resend waits on it.
        Failure::Unreachable(unreachable) => unreachable.into(),
        failure @ (Failure::TooLarge(_) | Failure::Other(_)) => failure.into(),
    }
}

#[cfg(test)]
mod tests;
