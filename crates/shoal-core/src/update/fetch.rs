//! Release files fetched over HTTPS, following the redirects a release
//! host answers with.
use std::{net::IpAddr, path::Path, time::Duration};

use anyhow::{Context as _, Result, bail, ensure};
use shoal_http::{Client, Method, Response, Url, header::LOCATION};
use tokio::io::AsyncWriteExt as _;

/// How many redirects one fetch follows.
const MAX_REDIRECTS: usize = 10;

/// The body of `url`, refused once it is longer than `bound` bytes or takes
/// longer than `timeout`.
pub(super) async fn text(
    http: &Client,
    url: &str,
    timeout: Duration,
    bound: usize,
) -> Result<String> {
    let response = get(http, url, timeout).await?;
    let body = shoal_http::read_body(response, bound).await?;
    String::from_utf8(body).with_context(|| format!("{url} is not text"))
}

/// Write the body of `url` to `destination`, refused once it takes longer
/// than `timeout`.
pub(super) async fn file(
    http: &Client,
    url: &str,
    destination: &Path,
    timeout: Duration,
) -> Result<()> {
    let mut response = get(http, url, timeout).await?;
    let mut file = tokio::fs::File::create(destination)
        .await
        .with_context(|| format!("create {}", destination.display()))?;
    while let Some(chunk) = response.chunk().await.context("read the response")? {
        file.write_all(&chunk).await?;
    }
    file.flush().await?;
    Ok(())
}

/// The successful response to a GET of `url`, after its redirects. The
/// timeout bounds each request with its body.
async fn get(http: &Client, url: &str, timeout: Duration) -> Result<Response> {
    let mut url = allowed(Url::parse(url).with_context(|| format!("{url} is not a URL"))?)?;
    for _ in 0..=MAX_REDIRECTS {
        let request = http.request(Method::GET, url.as_str()).timeout(timeout);
        let response = http.send(request.build()?).await?;
        let status = response.status();
        if status.is_redirection() {
            url = allowed(redirect(&url, &response)?)?;
            continue;
        }
        ensure!(status.is_success(), "GET {url}: {status}");
        return Ok(response);
    }
    bail!("GET {url}: more than {MAX_REDIRECTS} redirects")
}

/// Where `response`, an answer to `url`, redirects to.
fn redirect(url: &Url, response: &Response) -> Result<Url> {
    let location = (response.headers().get(LOCATION))
        .with_context(|| format!("GET {url}: a redirect without a location"))?
        .to_str()
        .with_context(|| format!("GET {url}: an unreadable redirect location"))?;
    url.join(location)
        .with_context(|| format!("GET {url}: a redirect to {location}, which is not a URL"))
}

/// `url`, refused unless it is HTTPS, or HTTP to this machine, which no
/// network between can change.
fn allowed(url: Url) -> Result<Url> {
    let host = url.host_str().unwrap_or_default();
    let address = host.trim_start_matches('[').trim_end_matches(']');
    let loopback = host == "localhost" || address.parse().is_ok_and(|ip: IpAddr| ip.is_loopback());
    match (url.scheme(), loopback) {
        ("https", _) | ("http", true) => Ok(url),
        _ => bail!("refusing {url}: releases download only over HTTPS"),
    }
}

#[cfg(test)]
mod tests;
