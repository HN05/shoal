//! The agent's request, read whole so the proxy can send it again, and as
//! the upstream receives it.
use anyhow::{Context, Result};
use bytes::Bytes;
use http_body_util::{BodyExt, Full};
use hyper::{
    HeaderMap, Method, Request,
    body::Incoming,
    header::{self, HeaderName, HeaderValue},
};

use crate::{Upstream, retry::Failure, stream::Protocol};

/// Headers that describe one connection, not the request, so they are
/// never forwarded.
pub(crate) const HOP_BY_HOP: [&str; 8] = [
    "connection",
    "keep-alive",
    "proxy-authenticate",
    "proxy-authorization",
    "proxy-connection",
    "te",
    "trailer",
    "upgrade",
];

/// Headers that carry the agent's credentials, which an upstream key
/// replaces.
const CREDENTIALS: [HeaderName; 2] = [header::AUTHORIZATION, HeaderName::from_static("x-api-key")];

/// An agent request the proxy keeps after a limit refused it, as the
/// upstream received it but without the agent's credentials, so its owner
/// can send it again with the proxy's own key. It holds only a request of
/// an API whose stream the proxy reads, with a UTF-8 body.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct StoredRequest {
    method: String,
    path_and_query: String,
    headers: Vec<(String, String)>,
    body: String,
}

/// An agent request read whole, so the proxy can send it again.
pub(crate) struct Buffered {
    method: Method,
    path_and_query: String,
    headers: HeaderMap,
    body: Bytes,
    /// The API it speaks, when the proxy reads its response stream.
    pub(crate) protocol: Option<Protocol>,
    /// What it names of what it asks for.
    pub(crate) requested: crate::Requested,
}

impl Buffered {
    pub(crate) async fn read(request: Request<Incoming>) -> Result<Self> {
        let (parts, body) = request.into_parts();
        let body = body
            .collect()
            .await
            .context("read the agent's request")?
            .to_bytes();
        let protocol = Protocol::of(parts.uri.path());
        let requested = crate::Requested {
            model: protocol.and_then(|_| named_model(&body)),
            api: protocol,
        };
        Ok(Self {
            method: parts.method,
            protocol,
            requested,
            path_and_query: parts
                .uri
                .path_and_query()
                .map_or("/", |path| path.as_str())
                .to_owned(),
            headers: parts.headers,
            body,
        })
    }

    /// The request read back from `stored`.
    pub(crate) fn stored(stored: &StoredRequest) -> Result<Self> {
        let mut headers = HeaderMap::new();
        for (name, value) in &stored.headers {
            headers.append(
                HeaderName::from_bytes(name.as_bytes())?,
                HeaderValue::from_str(value)?,
            );
        }
        let body = Bytes::from(stored.body.clone());
        let path = stored.path_and_query.split('?').next().unwrap_or_default();
        let protocol = Protocol::of(path).context("a stored request speaks a known API")?;
        Ok(Self {
            method: stored.method.parse()?,
            path_and_query: stored.path_and_query.clone(),
            protocol: Some(protocol),
            requested: crate::Requested {
                model: named_model(&body),
                api: Some(protocol),
            },
            headers,
            body,
        })
    }

    /// This request to keep, without the agent's credentials or the
    /// proxy's key; none for one whose API the proxy does not read, or
    /// whose body is not text.
    pub(crate) fn to_store(&self) -> Option<StoredRequest> {
        self.protocol?;
        let body = std::str::from_utf8(&self.body).ok()?.to_owned();
        let headers = (self.headers.iter())
            .filter(|(name, _)| kept(name) && !CREDENTIALS.contains(name))
            .filter_map(|(name, value)| Some((name.to_string(), value.to_str().ok()?.to_owned())))
            .collect();
        Some(StoredRequest {
            method: self.method.to_string(),
            path_and_query: self.path_and_query.clone(),
            headers,
            body,
        })
    }

    /// Whether a subagent sent the request: Codex names the thread a
    /// subagent's requests come from, or the kind of subagent, and Claude
    /// Code the subagent.
    pub(crate) fn sent_by_subagent(&self) -> bool {
        [
            "x-codex-parent-thread-id",
            "x-openai-subagent",
            "x-claude-code-agent-id",
        ]
        .iter()
        .any(|name| self.headers.contains_key(*name))
    }

    /// The stream that reports `failure` to an agent that streams this
    /// request, as its protocol does.
    pub(crate) fn failure_stream(
        &self,
        failure: Failure,
        error: Option<serde_json::Value>,
    ) -> Option<Bytes> {
        /// Only whether the request streams, so its conversation, which
        /// may be megabytes, is skipped rather than parsed.
        #[derive(serde::Deserialize)]
        struct Streams {
            #[serde(default)]
            stream: bool,
        }
        let request: Streams = serde_json::from_slice(&self.body).ok()?;
        if !request.stream {
            return None;
        }
        self.protocol?.failure_stream(failure, error)
    }

    /// This request addressed to `upstream`, with its own headers but the
    /// upstream's `Host`, and the upstream's key when it has one.
    pub(crate) fn to_upstream(&self, upstream: &Upstream) -> Result<Request<Full<Bytes>>> {
        let mut request = Request::builder()
            .method(self.method.clone())
            .uri(upstream.join(&self.path_and_query)?)
            .body(Full::new(self.body.clone()))?;
        let headers = request.headers_mut();
        let key = upstream.key();
        for (name, value) in &self.headers {
            let replaced = key.is_some() && CREDENTIALS.contains(name);
            if kept(name) && !replaced {
                headers.append(name, value.clone());
            }
        }
        headers.insert(header::HOST, HeaderValue::from_str(upstream.authority())?);
        if let Some(key) = key {
            headers.insert(header::AUTHORIZATION, key.clone());
        }
        // The proxy reads the stream, so it must arrive uncompressed.
        if self.protocol.is_some() {
            headers.insert(
                header::ACCEPT_ENCODING,
                HeaderValue::from_static("identity"),
            );
        }
        Ok(request)
    }
}

/// Whether the upstream gets header `name` as the agent sent it: neither
/// one of the connection's nor the proxy's own, and none the request's new
/// address or body sets.
fn kept(name: &HeaderName) -> bool {
    !HOP_BY_HOP.contains(&name.as_str())
        && name != crate::CLIENT_KEY_HEADER
        && name != header::HOST
        && name != header::CONTENT_LENGTH
}

/// The model a request's JSON `body` names, read without parsing the rest of
/// its conversation into values.
fn named_model(body: &[u8]) -> Option<String> {
    #[derive(serde::Deserialize)]
    struct Names {
        model: Option<String>,
    }
    serde_json::from_slice::<Names>(body).ok()?.model
}
