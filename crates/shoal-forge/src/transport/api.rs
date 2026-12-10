//! Sending REST requests as an [`Account`], and what a forge's responses
//! to them say.
use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use shoal_time::UnixTime;

use crate::transport::{
    account::Account,
    backend::{Backend, RepositoryEndpoints},
    download::MAX_DOWNLOAD_BYTES,
    http,
    resend::{Resend, Transient, resending},
    response::{Fetched, Headed, Response, Text},
};
use shoal_forge_types::ForgeRepo;
use shoal_forge_types::raw::HttpMethod;

pub(crate) const TIMEOUT: Duration = Duration::from_secs(30);
/// Bounds sending or fetching a file, which may be a large video.
pub(crate) const FILE_TIMEOUT: Duration = Duration::from_secs(600);
/// Bounds a response and the head the transport prints with it, unless
/// the request sets a lower one.
pub(crate) const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

/// One REST request; `endpoint` is relative to the forge's API root.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Request {
    pub method: HttpMethod,
    pub endpoint: String,
    pub body: Option<Value>,
    /// A response field that must be `true` for the request to have worked.
    pub confirm: Option<&'static str>,
    /// A file sent as the body instead of JSON.
    pub upload: Option<Upload>,
    pub resend: Resend,
    /// Header lines that make a read conditional on the body remembered
    /// for it.
    pub conditions: Vec<String>,
    /// Follow redirects, such as to where a forge keeps a job's log.
    pub redirects: bool,
    /// The most of the response, in bytes, it may have.
    pub max_bytes: usize,
    /// What a response longer than `max_bytes` gets.
    pub excess: Excess,
    /// Whether it changes something on the forge, which needs a login.
    pub changes: bool,
    /// The rate limit of its own the forge counts it against besides the
    /// one every request shares, such as GitHub's for searches.
    pub limit: Option<&'static str>,
    pub accepts: Accepts,
}

/// What a request asks the forge to answer with.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Accepts {
    Json,
    /// Plain text, such as a job's log.
    Text,
    /// Text of a media type the forge names, such as GitHub's diff of a PR.
    Media(&'static str),
    /// A file in whatever type it has, which may be a large video.
    File,
}

impl Accepts {
    /// The `Accept` header that asks for it, if any.
    pub fn header(self) -> Option<&'static str> {
        match self {
            Self::Json => Some("application/json"),
            Self::Text => Some("text/plain"),
            Self::Media(media) => Some(media),
            Self::File => None,
        }
    }
}

/// What a request gets from a response longer than its bound.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Excess {
    /// A failure.
    Refused,
    /// The response's last bytes within the bound, such as a long job
    /// log's end.
    StartLeftOut,
}

/// A file a request sends: as a multipart form's `field`, or as the raw
/// body without one.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Upload {
    pub path: PathBuf,
    pub content_type: &'static str,
    pub field: Option<&'static str>,
}

impl Request {
    pub fn get(endpoint: String) -> Self {
        Self::new(HttpMethod::Get, endpoint, None)
    }

    /// A request that is sent again after a failure that may pass when it
    /// is a read, since reading twice changes nothing.
    pub fn new(method: HttpMethod, endpoint: String, body: Option<Value>) -> Self {
        let changes = method != HttpMethod::Get;
        Self {
            method,
            endpoint,
            body,
            confirm: None,
            upload: None,
            resend: if changes {
                Resend::Never
            } else {
                Resend::Always
            },
            conditions: Vec::new(),
            redirects: false,
            max_bytes: MAX_RESPONSE_BYTES,
            excess: Excess::Refused,
            changes,
            limit: None,
            accepts: Accepts::Json,
        }
    }

    /// The GET of the file at `url`, following redirects to the storage
    /// that serves it.
    pub fn download(url: String) -> Self {
        Self {
            redirects: true,
            max_bytes: MAX_DOWNLOAD_BYTES,
            accepts: Accepts::File,
            ..Self::get(url)
        }
    }

    /// This request, asking for plain text.
    pub fn text(mut self) -> Self {
        self.accepts = Accepts::Text;
        self
    }

    /// This request, asking for text of the media type `media`.
    pub fn media(mut self, media: &'static str) -> Self {
        self.accepts = Accepts::Media(media);
        self
    }

    /// This request as a read whatever its method, such as a GraphQL query
    /// sent as a POST.
    pub fn reading(self) -> Self {
        Self {
            changes: false,
            ..self.repeatable()
        }
    }

    /// Follow the redirects the forge answers with, leaving the login out
    /// of a redirect to another host.
    pub fn redirected(mut self) -> Self {
        self.redirects = true;
        self
    }

    /// POST the file `upload` names, again if the forge did not get it.
    pub fn upload(endpoint: String, upload: Upload) -> Self {
        Self {
            upload: Some(upload),
            resend: Resend::Unreceived,
            ..Self::new(HttpMethod::Post, endpoint, None)
        }
    }

    pub fn limited(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }

    /// This request, keeping the last `bytes` of a longer response.
    pub fn tail_limited(self, bytes: usize) -> Self {
        Self {
            excess: Excess::StartLeftOut,
            ..self.limited(bytes)
        }
    }

    /// Count it against the forge's rate limit `limit`, which limits it
    /// apart from other requests.
    pub fn counted_against(mut self, limit: &'static str) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Send again after any failure that may pass, since sending it twice
    /// does no more than sending it once.
    pub fn repeatable(mut self) -> Self {
        self.resend = Resend::Always;
        self
    }

    pub(crate) fn timeout(&self) -> Duration {
        if self.upload.is_some() || self.accepts == Accepts::File {
            FILE_TIMEOUT
        } else {
            TIMEOUT
        }
    }

    pub fn confirming(mut self, field: &'static str) -> Self {
        self.confirm = Some(field);
        self
    }

    /// This request, sent with the header lines `conditions`.
    fn conditional(&self, conditions: Vec<String>) -> Self {
        Self {
            conditions,
            ..self.clone()
        }
    }
}

/// Sending requests and reading pages.
#[shoal_forge_derive::extension(pub(crate) TransportRequests)]
impl ForgeRepo {
    pub(crate) fn repo_endpoint(&self, path: &str) -> String {
        self.kind().repo_endpoint(self, path)
    }

    pub(crate) async fn read_repository(&self, account: &Account) -> Result<Value> {
        let endpoint = self.repo_endpoint("");
        let read = Request::get(endpoint.trim_end_matches('/').into());
        self.send(account, &read).await
    }

    /// The response body, or null for an empty one.
    pub(crate) async fn send(&self, account: &Account, request: &Request) -> Result<Value> {
        async {
            let exchange = || async { Ok(self.exchange(account, request, &[]).await??) };
            let body = resending(request.resend, exchange).await?;
            if let Some(failure) = self.kind().reported_failure(&body) {
                bail!("{failure}");
            }
            if let Some(field) = request.confirm {
                ensure!(
                    body[field] == true,
                    "{}",
                    body["message"]
                        .as_str()
                        .unwrap_or("the forge did not confirm the change")
                );
            }
            Ok(body)
        }
        .await
        .with_context(|| format!("{} {}", request.method.as_str(), request.endpoint))
    }

    /// The body of the response to `request`, or the forge's refusal when
    /// its status is among `refusals`, refused without sending it while the
    /// forge limits the account's requests. A read the account made before
    /// is conditional on the body it got, which stands for the response when
    /// the forge reports it unchanged.
    async fn exchange(
        &self,
        account: &Account,
        request: &Request,
        refusals: &[u16],
    ) -> Result<Result<Value, Refusal>> {
        let read = request.method == HttpMethod::Get;
        let url = format!("{}/{}", self.host, request.endpoint);
        let memory = account.memory();
        let recalled = read.then(|| memory.recall(&url)).flatten();
        let response = match &recalled {
            Some((conditions, _)) => {
                let conditional = request.conditional(conditions.clone());
                self.within_limit(account, &conditional).await?
            }
            None => self.within_limit(account, request).await?,
        };
        if let (304, Some((_, body))) = (response.status, recalled) {
            return Ok(Ok(body));
        }
        if refusals.contains(&response.status) {
            return Ok(Err(Refusal::of(&response)));
        }
        let body = json_body(response.success_body()?)?;
        if read {
            memory.remember(&url, &response, &body);
        }
        Ok(Ok(body))
    }

    /// The body of the read `request`, or the status of a refusal among
    /// `refusals`, which tells the caller something about the repository,
    /// such as an endpoint that does not apply to it.
    pub(crate) async fn read_refusable(
        &self,
        account: &Account,
        request: &Request,
        refusals: &[u16],
    ) -> Result<Result<Value, u16>> {
        let response = self.send_refusable(account, request, refusals).await?;
        Ok(response.map_err(|refusal| refusal.status))
    }

    /// The body of the response to `request`, or the forge's refusal when
    /// its status is among `refusals`, for a caller that tells from the
    /// refusal why the forge would not act.
    pub(crate) async fn send_refusable(
        &self,
        account: &Account,
        request: &Request,
        refusals: &[u16],
    ) -> Result<Result<Value, Refusal>> {
        resending(request.resend, || self.exchange(account, request, refusals))
            .await
            .with_context(|| format!("{} {}", request.method.as_str(), request.endpoint))
    }

    /// The text of the response to `request`, which need not be JSON, such
    /// as a job log; it is not remembered for a conditional read.
    pub(crate) async fn read_text(&self, account: &Account, request: &Request) -> Result<Text> {
        resending(request.resend, || async {
            let response = self.within_limit(account, request).await?;
            response.success_text()
        })
        .await
        .with_context(|| format!("{} {}", request.method.as_str(), request.endpoint))
    }

    /// The bytes of the response to `request`, as the forge served them,
    /// such as a diff of files in any encoding.
    pub(crate) async fn read_bytes(&self, account: &Account, request: &Request) -> Result<Vec<u8>> {
        let bytes = self.read_bytes_refusable(account, request, &[]).await?;
        bytes.map_err(|status| anyhow::anyhow!("HTTP {status}"))
    }

    /// The bytes of the response to `request`, or the status of a refusal
    /// among `refusals`, which tells the caller something about the
    /// repository, such as an endpoint its forge lacks.
    pub(crate) async fn read_bytes_refusable(
        &self,
        account: &Account,
        request: &Request,
        refusals: &[u16],
    ) -> Result<Result<Vec<u8>, u16>> {
        resending(request.resend, || async {
            let fetched = self.fetch_within_limit(account, request).await?;
            if refusals.contains(&fetched.status) {
                return Ok(Err(fetched.status));
            }
            fetched.success_bytes().map(Ok)
        })
        .await
        .with_context(|| format!("{} {}", request.method.as_str(), request.endpoint))
    }

    /// The response to `request`, refused without sending it while the
    /// forge limits the account's requests, or when it is a change and the
    /// account has no login for the host.
    async fn within_limit(&self, account: &Account, request: &Request) -> Result<Response> {
        let fetched = self.fetch_within_limit(account, request).await?;
        Ok(fetched.decoded())
    }

    /// [`Self::within_limit`]'s response with its body kept as bytes.
    async fn fetch_within_limit(&self, account: &Account, request: &Request) -> Result<Fetched> {
        if request.changes {
            account.require_login(self)?;
        }
        let kind = self.kind();
        let exchange = kind.send(self, account, request);
        self.limited(account, request.limit, exchange).await
    }

    /// The response `exchange` gets as `account`, refused without starting
    /// it while the forge limits the account's requests, or those that count
    /// against `limit`, and recording the limit the response reports.
    pub(crate) async fn limited<T: Headed>(
        &self,
        account: &Account,
        limit: Option<&'static str>,
        exchange: impl Future<Output = Result<T>>,
    ) -> Result<T> {
        let memory = account.memory();
        memory.check_limit(&self.host, limit, UnixTime::now())?;
        let response = exchange.await?;
        let refused = response.status() == 401;
        if refused {
            account.refused(&self.host);
        }
        memory.observe_login(&self.host, refused, UnixTime::now());
        // Relative limits count from the response, which may have taken a while.
        memory.observe_limit(&self.host, limit, &response, UnixTime::now())?;
        Ok(response)
    }

    /// The response to `request` at `url`, signed in as `account` to this
    /// repository's host.
    pub(crate) async fn send_signed(
        &self,
        account: &Account,
        url: &str,
        request: &Request,
    ) -> Result<Fetched> {
        let signature = account.authorization(self).await?;
        http::fetch(account.http(), url, signature, request).await
    }

    /// Every item of a paginated list endpoint, read as `account`.
    pub(crate) async fn pages(&self, account: &Account, endpoint: &str) -> Result<Vec<Value>> {
        let mut items = Vec::new();
        self.pages_while(account, endpoint, |batch| {
            items.extend(batch.iter().cloned());
            Ok(true)
        })
        .await?;
        Ok(items)
    }

    /// The list an endpoint that ignores pages answers, read as `account`.
    pub(crate) async fn whole_list(&self, account: &Account, endpoint: &str) -> Result<Vec<Value>> {
        let response = self.send(account, &Request::get(endpoint.into())).await?;
        let (list, _) = (self.kind().page(&response, usize::MAX))
            .with_context(|| format!("{endpoint} is not a list"))?;
        Ok(list.to_vec())
    }

    /// Hand each page of a paginated list endpoint, read as `account`, to
    /// `visit` until it returns false or no page follows.
    pub(crate) async fn pages_while(
        &self,
        account: &Account,
        endpoint: &str,
        mut visit: impl FnMut(&[Value]) -> Result<bool>,
    ) -> Result<()> {
        for page in 1.. {
            let (request, size) = self.page_request(endpoint, page);
            let response = self.send(account, &request).await?;
            let (batch, more) = self.listed_page(endpoint, &response, size)?;
            if !visit(batch)? || !more {
                break;
            }
        }
        Ok(())
    }

    /// Every item of a paginated list endpoint, read as `account`, or the
    /// forge's refusal when its status is among `refusals`, for a caller
    /// that tells from it why the list is not there.
    pub(crate) async fn refusable_pages(
        &self,
        account: &Account,
        endpoint: &str,
        refusals: &[u16],
    ) -> Result<Result<Vec<Value>, Refusal>> {
        let mut items = Vec::new();
        for page in 1.. {
            let (request, size) = self.page_request(endpoint, page);
            let response = match self.send_refusable(account, &request, refusals).await? {
                Ok(response) => response,
                Err(refusal) => return Ok(Err(refusal)),
            };
            let (batch, more) = self.listed_page(endpoint, &response, size)?;
            items.extend(batch.iter().cloned());
            if !more {
                break;
            }
        }
        Ok(Ok(items))
    }

    /// The read of page `page` of the list at `endpoint`, and the size of
    /// its pages.
    fn page_request(&self, endpoint: &str, page: usize) -> (Request, usize) {
        let separator = if endpoint.contains('?') { '&' } else { '?' };
        let (size, page_size) = self.kind().page_size();
        let request = Request::get(format!(
            "{endpoint}{separator}{size}={page_size}&page={page}"
        ));
        (request, page_size)
    }

    /// The items of `response`, a page of `size` of the list at `endpoint`,
    /// and whether another page follows.
    fn listed_page<'a>(
        &self,
        endpoint: &str,
        response: &'a Value,
        size: usize,
    ) -> Result<(&'a [Value], bool)> {
        (self.kind().page(response, size)).with_context(|| format!("{endpoint} is not a list"))
    }
}

/// A page that is a JSON array; another follows while pages are full.
pub(crate) fn full_page(response: &Value, size: usize) -> Option<(&[Value], bool)> {
    let batch = response.as_array()?;
    Some((batch, batch.len() >= size))
}

/// Percent-encode `text` for a URL path or query, keeping `/` when `slash`.
pub(crate) fn encode(text: &str, slash: bool) -> String {
    let mut encoded = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) || (slash && byte == b'/') {
            encoded.push(byte.into());
        } else {
            encoded.push_str(&format!("%{byte:02X}"));
        }
    }
    encoded
}

/// A response the forge refused a request with.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub status: u16,
    /// The message its body carries, or the body itself.
    pub message: String,
}

impl Refusal {
    /// The failure of `request` that this refusal stands for, when it tells
    /// the caller nothing.
    pub fn failure(self, request: &Request) -> anyhow::Error {
        anyhow::Error::new(self).context(format!(
            "{} {}",
            request.method.as_str(),
            request.endpoint
        ))
    }

    fn of(response: &Response) -> Self {
        let body = &response.body;
        let message = (error_message(body))
            .or_else(|| serde_json::from_str::<String>(body).ok())
            .unwrap_or_else(|| body.trim().chars().take(500).collect());
        Self {
            status: response.status,
            message,
        }
    }
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "HTTP {}: {}", self.status, self.message)
    }
}

impl std::error::Error for Refusal {}

/// A JSON body, or null for an empty one.
pub(crate) fn json_body(text: &str) -> Result<Value> {
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(text).context("invalid JSON response")
}

/// The message a forge's JSON error body carries; GitLab reports invalid
/// fields as a map of messages, and some failures as `error`.
fn error_message(text: &str) -> Option<String> {
    let body: Value = serde_json::from_str(text).ok()?;
    if let Some(fields) = body["message"].as_object() {
        let fields: Vec<_> = fields
            .iter()
            .map(|(field, errors)| match errors.as_array() {
                Some(errors) => format!(
                    "{field} {}",
                    errors
                        .iter()
                        .filter_map(Value::as_str)
                        .collect::<Vec<_>>()
                        .join(", ")
                ),
                None => format!("{field}: {errors}"),
            })
            .collect();
        return Some(fields.join("; "));
    }
    let message = body["message"]
        .as_str()
        .or(body["error"].as_str())
        .or(body["error"]["message"].as_str())?;
    let details: Vec<_> = body["errors"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|error| error["message"].as_str().or(error.as_str()))
        .collect();
    Some(if details.is_empty() {
        message.to_owned()
    } else {
        format!("{message}: {}", details.join("; "))
    })
}

/// `bytes` in MiB when it is a whole number of them.
pub(crate) fn size(bytes: usize) -> String {
    const MIB: usize = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

/// The body of a successful response, or the error a failed one reports.
pub(crate) fn http_body(status: u16, body: &str) -> Result<&str> {
    if !(200..300).contains(&status) {
        let detail = error_message(body).unwrap_or_else(|| body.chars().take(500).collect());
        let message = match detail.trim() {
            "" => format!("HTTP {status}"),
            detail => format!("HTTP {status}: {detail}"),
        };
        match Transient::from_status(status, message.clone()) {
            Some(transient) => return Err(transient.into()),
            None => bail!(message),
        }
    }
    Ok(body)
}

#[cfg(test)]
mod tests;
