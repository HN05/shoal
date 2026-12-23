use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail, ensure};
use serde_json::Value;
use shoal_time::UnixTime;

use crate::items::action::Unanswered;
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
pub(crate) const FILE_TIMEOUT: Duration = Duration::from_secs(600);
pub(crate) const MAX_RESPONSE_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Request {
    pub method: HttpMethod,
    pub endpoint: String,
    pub body: Option<Value>,
    pub confirm: Option<&'static str>,
    pub upload: Option<Upload>,
    pub resend: Resend,
    pub conditions: Vec<String>,
    pub redirects: bool,
    pub max_bytes: usize,
    pub excess: Excess,
    pub changes: bool,
    pub limit: Option<&'static str>,
    pub accepts: Accepts,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Accepts {
    Json,
    Text,
    Media(&'static str),
    File,
}

impl Accepts {
    pub fn header(self) -> Option<&'static str> {
        match self {
            Self::Json => Some("application/json"),
            Self::Text => Some("text/plain"),
            Self::Media(media) => Some(media),
            Self::File => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Excess {
    Refused,
    StartLeftOut,
}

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

    pub fn download(url: String) -> Self {
        Self {
            redirects: true,
            max_bytes: MAX_DOWNLOAD_BYTES,
            accepts: Accepts::File,
            ..Self::get(url)
        }
    }

    pub fn text(mut self) -> Self {
        self.accepts = Accepts::Text;
        self
    }

    pub fn media(mut self, media: &'static str) -> Self {
        self.accepts = Accepts::Media(media);
        self
    }

    pub fn reading(self) -> Self {
        Self {
            changes: false,
            ..self.repeatable()
        }
    }

    pub fn redirected(mut self) -> Self {
        self.redirects = true;
        self
    }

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

    pub fn tail_limited(self, bytes: usize) -> Self {
        Self {
            excess: Excess::StartLeftOut,
            ..self.limited(bytes)
        }
    }

    pub fn counted_against(mut self, limit: &'static str) -> Self {
        self.limit = Some(limit);
        self
    }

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

    fn conditional(&self, conditions: Vec<String>) -> Self {
        Self {
            conditions,
            ..self.clone()
        }
    }
}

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
            Some(earlier) => {
                let conditional = request.conditional(earlier.conditions.clone());
                self.within_limit(account, &conditional).await?
            }
            None => self.within_limit(account, request).await?,
        };
        if let (304, Some(earlier)) = (response.status, recalled) {
            return Ok(Ok(json_body(&earlier.text()?)?));
        }
        if refusals.contains(&response.status) {
            return Ok(Err(Refusal::of(&response)));
        }
        // A change the forge answered may have taken effect, however its
        // answer reads.
        let body = json_body(response.success_body()?).map_err(|error| match read {
            true => error,
            false => error.context(Unanswered),
        })?;
        if read {
            memory.remember(&url, &response);
        }
        Ok(Ok(body))
    }

    pub(crate) async fn read_refusable(
        &self,
        account: &Account,
        request: &Request,
        refusals: &[u16],
    ) -> Result<Result<Value, u16>> {
        let response = self.send_refusable(account, request, refusals).await?;
        Ok(response.map_err(|refusal| refusal.status))
    }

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

    /// Reads past the remembered reads, since a response that confirms one
    /// may leave its headers out.
    pub(crate) async fn read_header(
        &self,
        account: &Account,
        endpoint: &str,
        header: &str,
    ) -> Result<Option<String>> {
        let request = Request::get(endpoint.into());
        resending(request.resend, || async {
            let response = self.within_limit(account, &request).await?;
            response.success_body()?;
            Ok(response.header(header).map(str::to_owned))
        })
        .await
        .with_context(|| format!("GET {endpoint}"))
    }

    pub(crate) async fn read_text(&self, account: &Account, request: &Request) -> Result<Text> {
        resending(request.resend, || async {
            let response = self.within_limit(account, request).await?;
            response.success_text()
        })
        .await
        .with_context(|| format!("{} {}", request.method.as_str(), request.endpoint))
    }

    pub(crate) async fn read_bytes(&self, account: &Account, request: &Request) -> Result<Vec<u8>> {
        let bytes = self.read_bytes_refusable(account, request, &[]).await?;
        bytes.map_err(|status| anyhow::anyhow!("HTTP {status}"))
    }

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

    async fn within_limit(&self, account: &Account, request: &Request) -> Result<Response> {
        let fetched = self.fetch_within_limit(account, request).await?;
        Ok(fetched.decoded())
    }

    async fn fetch_within_limit(&self, account: &Account, request: &Request) -> Result<Fetched> {
        if request.changes {
            account.require_login(self)?;
        }
        let kind = self.kind();
        let exchange = kind.send(self, account, request);
        self.limited(account, request.limit, exchange).await
    }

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

    pub(crate) async fn send_signed(
        &self,
        account: &Account,
        url: &str,
        request: &Request,
    ) -> Result<Fetched> {
        let signature = account.authorization(self).await?;
        http::fetch(account.http(), url, signature, request).await
    }

    pub(crate) async fn pages(&self, account: &Account, endpoint: &str) -> Result<Vec<Value>> {
        let mut items = Vec::new();
        self.pages_while(account, endpoint, |batch| {
            items.extend(batch.iter().cloned());
            Ok(true)
        })
        .await?;
        Ok(items)
    }

    pub(crate) async fn whole_list(&self, account: &Account, endpoint: &str) -> Result<Vec<Value>> {
        let response = self.send(account, &Request::get(endpoint.into())).await?;
        let (list, _) = (self.kind().page(&response, usize::MAX))
            .with_context(|| format!("{endpoint} is not a list"))?;
        Ok(list.to_vec())
    }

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

    pub(crate) async fn read_page(
        &self,
        account: &Account,
        endpoint: &str,
        page: usize,
    ) -> Result<(Vec<Value>, bool)> {
        let (request, size) = self.page_request(endpoint, page);
        let response = self.send(account, &request).await?;
        let (batch, more) = self.listed_page(endpoint, &response, size)?;
        Ok((batch.to_vec(), more))
    }

    fn page_request(&self, endpoint: &str, page: usize) -> (Request, usize) {
        let separator = if endpoint.contains('?') { '&' } else { '?' };
        let (size, page_size) = self.kind().page_size();
        let request = Request::get(format!(
            "{endpoint}{separator}{size}={page_size}&page={page}"
        ));
        (request, page_size)
    }

    fn listed_page<'a>(
        &self,
        endpoint: &str,
        response: &'a Value,
        size: usize,
    ) -> Result<(&'a [Value], bool)> {
        (self.kind().page(response, size)).with_context(|| format!("{endpoint} is not a list"))
    }
}

pub(crate) fn full_page(response: &Value, size: usize) -> Option<(&[Value], bool)> {
    let batch = response.as_array()?;
    Some((batch, batch.len() >= size))
}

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

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Refusal {
    pub status: u16,
    pub message: String,
}

impl Refusal {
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

pub(crate) fn json_body(text: &str) -> Result<Value> {
    if text.trim().is_empty() {
        return Ok(Value::Null);
    }
    serde_json::from_str(text).context("invalid JSON response")
}

/// GitLab reports invalid fields as a map of messages, and some failures as
/// `error`.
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

pub(crate) fn size(bytes: usize) -> String {
    const MIB: usize = 1024 * 1024;
    if bytes >= MIB && bytes.is_multiple_of(MIB) {
        format!("{} MiB", bytes / MIB)
    } else {
        format!("{bytes} bytes")
    }
}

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
