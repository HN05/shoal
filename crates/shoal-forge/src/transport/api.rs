//! Sending REST requests as an [`Account`] through curl, which reads the
//! token on stdin, never on its command line.
use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use shoal_time::UnixTime;
use tokio::process::Command;

use crate::transport::{
    account::Account,
    backend::{Backend, RepositoryEndpoints},
    programs,
    resend::{Resend, Transient, resending},
    response::{Headed, Response, WRITE_OUT, split_output},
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
    /// Whether it changes something on the forge, which needs a login.
    pub changes: bool,
    /// The rate limit of its own the forge counts it against besides the
    /// one every request shares, such as GitHub's for searches.
    pub limit: Option<&'static str>,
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
            changes,
            limit: None,
        }
    }

    /// This request as a read whatever its method, such as a GraphQL query
    /// sent as a POST.
    pub fn reading(self) -> Self {
        Self {
            changes: false,
            ..self.repeatable()
        }
    }

    /// Follow the redirects the forge answers with; curl leaves the
    /// authorization out of a redirect to another host.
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

    fn timeout(&self) -> Duration {
        if self.upload.is_some() {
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
    pub(crate) async fn read_text(&self, account: &Account, request: &Request) -> Result<String> {
        resending(request.resend, || async {
            let response = self.within_limit(account, request).await?;
            response.success_body().map(str::to_owned)
        })
        .await
        .with_context(|| format!("{} {}", request.method.as_str(), request.endpoint))
    }

    /// The response to `request`, refused without sending it while the
    /// forge limits the account's requests, or when it is a change and the
    /// account has no login for the host.
    async fn within_limit(&self, account: &Account, request: &Request) -> Result<Response> {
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
        if response.status() == 401 {
            account.refused(&self.host);
        }
        // Relative limits count from the response, which may have taken a while.
        memory.observe_limit(&self.host, limit, &response, UnixTime::now())?;
        Ok(response)
    }

    /// Send with curl, passing the authorization header on stdin so no
    /// command line shows it.
    pub(crate) async fn curl_send(
        &self,
        url: &str,
        authorization: Option<Vec<u8>>,
        request: &Request,
    ) -> Result<Response> {
        let mut curl = Command::new(programs::CURL);
        // -q first: a user .curlrc must not trace the token header. Without
        // globbing, braces and brackets in a path send one request, as given.
        curl.args(["-q", "-sS", "--globoff", "--max-time"])
            .arg(request.timeout().as_secs().to_string())
            .args([
                "-X",
                request.method.as_str(),
                "-H",
                "Accept: application/json",
                // The heads go before the body, since sandboxes such as
                // Codex's refuse opening /dev/stderr.
                "-D",
                "-",
                "-w",
                WRITE_OUT,
            ]);
        for condition in &request.conditions {
            curl.args(["-H", condition]);
        }
        if request.redirects {
            curl.args(["-L", "--max-redirs", "5"]);
        }
        if let Some(upload) = &request.upload {
            curl.args(upload_args(upload)?);
        } else if let Some(body) = &request.body {
            curl.args(["-H", "Content-Type: application/json", "--data-binary"])
                .arg(body.to_string());
        }
        curl.args(["-K", "-", url]);
        let output = shoal_subprocess::Run::new(curl)
            .input(authorization.unwrap_or_default())
            .timeout(request.timeout())
            .output_limit(request.max_bytes)
            .capture()
            .await
            .map_err(|error| curl_unrun(error, request.max_bytes))?;
        if !output.status.success() {
            return Err(curl_failure(&output));
        }
        let split = split_output(&output.stdout)?;
        let body =
            std::str::from_utf8(&output.stdout[split.body]).context("curl output is not UTF-8")?;
        Ok(Response {
            status: split.status,
            headers: split.headers,
            body: body.to_owned(),
        })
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

/// Why curl did not run to its end: a timeout may pass, a missing curl or
/// a response over `limit` bytes will not.
fn curl_unrun(error: std::io::Error, limit: usize) -> anyhow::Error {
    match error.kind() {
        std::io::ErrorKind::TimedOut => Transient::Interrupted(error.to_string()).into(),
        std::io::ErrorKind::NotFound => {
            anyhow::Error::new(error).context("curl is required for this forge's API requests")
        }
        _ => unrun(error, limit, "read curl's response"),
    }
}

/// Why a program sending a request did not run to its end: a response over
/// `limit` bytes, which asking for fewer items avoids, or `failure`.
pub(crate) fn unrun(
    error: std::io::Error,
    limit: usize,
    failure: impl std::fmt::Display + Send + Sync + 'static,
) -> anyhow::Error {
    if error.kind() == std::io::ErrorKind::FileTooLarge {
        return anyhow::anyhow!(
            "the response is larger than {}; request fewer items, such as with a smaller page",
            size(limit)
        );
    }
    anyhow::Error::new(error).context(failure)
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

/// The failure curl's exit reports, marked when it may pass.
pub(crate) fn curl_failure(output: &std::process::Output) -> anyhow::Error {
    let message = format!(
        "curl failed ({}): {}",
        output.status,
        shoal_subprocess::diagnostic(&output.stderr).trim()
    );
    match Transient::from_curl(output.status.code(), message.clone()) {
        Some(transient) => transient.into(),
        None => anyhow::anyhow!(message),
    }
}

/// The body of a successful curl response, or the error a failed one reports.
pub(crate) fn curl_body(text: &str) -> Result<&str> {
    let (status, body) = curl_status(text)?;
    http_body(status, body)
}

/// The status of curl's output, which ends with the one `-w` appends on its
/// own line, and the body before it.
fn curl_status(text: &str) -> Result<(u16, &str)> {
    let (body, status) = text.rsplit_once('\n').unwrap_or(("", text));
    let status = status
        .trim()
        .parse()
        .context("response has no HTTP status")?;
    Ok((status, body))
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

/// curl's arguments that send `upload`: a form field, whose quoted file name
/// escapes what curl reads specially, or the raw body.
fn upload_args(upload: &Upload) -> Result<Vec<String>> {
    let path = upload
        .path
        .to_str()
        .context("the attached file's path is not UTF-8")?;
    Ok(match upload.field {
        Some(field) => {
            let quoted = path.replace('\\', "\\\\").replace('"', "\\\"");
            vec![
                "-F".into(),
                format!("{field}=@\"{quoted}\";type={}", upload.content_type),
            ]
        }
        None => vec![
            "-H".into(),
            format!("Content-Type: {}", upload.content_type),
            "--data-binary".into(),
            format!("@{path}"),
        ],
    })
}

#[cfg(test)]
mod tests;
