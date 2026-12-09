//! A local HTTP proxy between an AI agent and its API upstream, such as
//! CLIProxyAPI or a provider's own API. It forwards each request with the
//! agent's own credentials and leaves what its reports mean to its owner.
mod clock;
mod forward;
mod probe;
mod request;
mod response;
mod retry;
mod stream;
mod upstream;

use std::{net::SocketAddr, sync::Arc, time::Duration};

use tokio::{net::TcpListener, sync::mpsc::UnboundedSender};

pub use probe::{Probed, probe};
pub use request::StoredRequest;
pub use retry::Failure;
pub use stream::Protocol;
pub use upstream::Upstream;

/// What the proxy tells its owner about the requests it retries, and those
/// the agent's subagents send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Event {
    /// A subagent of the agent's sent a request, which the proxy forwards.
    SubagentRequest,
    /// Attempt `attempt` failed, and the proxy tries again after `wait`.
    Retrying {
        failure: Failure,
        attempt: u32,
        wait: Duration,
        requested: Requested,
    },
    /// A limit of the account's refused `request`, which the agent gets
    /// the refusal of next: the request kept to send again, without the
    /// agent's credentials.
    Refused {
        request: Box<StoredRequest>,
        requested: Requested,
    },
    /// The proxy gave up on a failure it retries, or passed on one inside a
    /// stream that no retry fixes, so the agent gets it;
    /// `in_stream` when it arrives inside a response stream, `wait` when the
    /// upstream said how long it would refuse, such as until a usage limit
    /// resets, and `subagent` when a subagent of the agent's sent the
    /// request, so its failure ends none of the agent's own turns;
    /// `retry_after` is the wait its `Retry-After` alone asked for.
    Failed {
        failure: Failure,
        in_stream: bool,
        wait: Option<Duration>,
        retry_after: Option<Duration>,
        subagent: bool,
        requested: Requested,
    },
    /// The upstream answered a request, which ends any outage: the account
    /// is under no limit that refuses it, for the model it named.
    Answered(Requested),
}

/// What a request named of what it asks the upstream for, which an upstream
/// limit belongs to.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Requested {
    /// The model its body names.
    pub model: Option<String>,
    /// The API it speaks, when the proxy reads its responses.
    pub api: Option<Protocol>,
}

/// The header a client names the proxy's key in. Any local user can reach
/// a loopback port, so the proxy answers only clients that know its key,
/// which travels in their private environment rather than on a command
/// line others can read; the upstream never sees it.
pub const CLIENT_KEY_HEADER: &str = "x-shoal-proxy-key";

/// A proxy listening on a loopback port.
pub struct Proxy {
    listener: TcpListener,
    forwarder: Arc<forward::Forwarder>,
}

impl Proxy {
    /// Listen on a free loopback port for requests to forward to `upstream`
    /// from clients that send `client_key` in [`CLIENT_KEY_HEADER`], telling
    /// `events` about retries.
    pub async fn bind(
        upstream: Upstream,
        client_key: &str,
        events: UnboundedSender<Event>,
    ) -> std::io::Result<Self> {
        let client_key = hyper::header::HeaderValue::from_str(client_key)
            .map_err(|error| std::io::Error::new(std::io::ErrorKind::InvalidInput, error))?;
        let clock = Arc::new(clock::Tokio::new());
        Self::bind_with(upstream, Some(client_key), events, retry::POLICY, clock).await
    }

    async fn bind_with(
        upstream: Upstream,
        client_key: Option<hyper::header::HeaderValue>,
        events: UnboundedSender<Event>,
        policy: retry::Policy,
        clock: Arc<dyn clock::Clock>,
    ) -> std::io::Result<Self> {
        let listener = TcpListener::bind(("127.0.0.1", 0)).await?;
        let forwarder = forward::Forwarder::new(upstream, client_key, events, policy, clock);
        Ok(Self {
            listener,
            forwarder: Arc::new(forwarder),
        })
    }

    /// The address agents send their requests to.
    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }

    /// Serve each connection until the listener fails.
    pub async fn serve(self) -> std::io::Result<()> {
        loop {
            let (stream, _) = self.listener.accept().await?;
            tokio::spawn(self.forwarder.clone().serve_connection(stream));
        }
    }
}

#[cfg(test)]
mod tests;
