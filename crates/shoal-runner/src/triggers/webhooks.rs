use shoal_daemon_base::slow_record::Unit;
use shoal_protocol::slow_units::UnitKind;
use std::{convert::Infallible, net::SocketAddr, sync::Arc, time::Duration};

use anyhow::{Context as _, Result};
use http_body_util::{BodyExt, Empty, Limited};
use hyper::{
    HeaderMap, Method, Request, Response, StatusCode,
    body::{Bytes, Incoming},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use shoal_daemon_base::alerts::{About, NewAlert};
use shoal_protocol::{alerts::AlertKind, triggers::WebhookRequest};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::Semaphore,
};

use crate::{Runner, daemon::Daemon, log};

mod delivery;
pub(super) mod failing;

use delivery::Delivered;

pub(crate) const MAX_BODY: usize = 5 * 1024 * 1024;

/// A request past these gets `503`, so that requests cannot take the daemon's
/// memory or start unbounded secret commands.
pub(crate) const MAX_DELIVERIES: usize = 16;

const HEADER_READ_TIMEOUT: Duration = Duration::from_secs(30);
const BODY_READ_TIMEOUT: Duration = Duration::from_secs(30);

/// A failure to bind waits for a reload.
struct Bound {
    address: Option<SocketAddr>,
    listener: Option<TcpListener>,
}

pub async fn run(runner: Arc<Runner>, daemon: Arc<dyn Daemon>) {
    let mut reloaded = runner.config.watch();
    let deliveries = Arc::new(Semaphore::new(MAX_DELIVERIES));
    let mut bound = Bound {
        address: None,
        listener: None,
    };
    loop {
        let address = runner.webhook_address(&*daemon);
        // A reload may also fix what kept the address from binding.
        if bound.address != address || bound.listener.is_none() {
            drop(bound.listener.take());
            bound = Bound {
                address,
                listener: runner.bind_webhooks(address).await,
            };
        }
        tokio::select! {
            _ = reloaded.changed() => {}
            () = accept(&runner, &daemon, &deliveries, bound.listener.as_ref()) => {}
        }
        reloaded.borrow_and_update();
    }
}

impl Runner {
    /// None in a daemon that leaves the user's config to the installed Shoal.
    pub(super) fn webhook_address(&self, daemon: &dyn Daemon) -> Option<SocketAddr> {
        let address = self.config().machine.webhooks.listen;
        address.filter(|_| daemon.settings().acts_on_global_config())
    }

    /// The user hears of a failure to bind.
    pub(super) async fn bind_webhooks(&self, address: Option<SocketAddr>) -> Option<TcpListener> {
        let address = address?;
        match TcpListener::bind(address).await {
            Ok(listener) => Some(listener),
            Err(error) => {
                let message = format!(
                    "Shoal could not listen for webhooks on {address}: {error}; change [machine.webhooks] listen and run shoal config reload"
                );
                log!("webhooks: {message}");
                let kind = AlertKind::EnvironmentProblem;
                let alert = NewAlert::shoal(kind, About::default(), message);
                self.notifications.notify_user(alert).await;
                None
            }
        }
    }
}

/// `None` never accepts.
async fn accept(
    runner: &Arc<Runner>,
    daemon: &Arc<dyn Daemon>,
    deliveries: &Arc<Semaphore>,
    listener: Option<&TcpListener>,
) {
    let Some(listener) = listener else {
        return std::future::pending().await;
    };
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let (runner, daemon) = (runner.clone(), daemon.clone());
                tokio::spawn(serve(runner, daemon, deliveries.clone(), stream));
            }
            Err(error) => {
                log!("webhooks: accept failed: {error}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve(
    runner: Arc<Runner>,
    daemon: Arc<dyn Daemon>,
    deliveries: Arc<Semaphore>,
    stream: TcpStream,
) {
    let service = service_fn(move |request| {
        let (runner, daemon) = (runner.clone(), daemon.clone());
        let deliveries = deliveries.clone();
        async move {
            let responded = respond(&runner, &daemon, deliveries, request);
            let unit = Unit::new(UnitKind::Request, "webhook");
            Ok::<_, Infallible>(runner.slow_record.timed(unit, &None, responded).await)
        }
    });
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(HEADER_READ_TIMEOUT)
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

/// `202` comes once accepted, before its firing runs, so what the filter and
/// key decide never shows.
async fn respond(
    runner: &Arc<Runner>,
    daemon: &Arc<dyn Daemon>,
    deliveries: Arc<Semaphore>,
    request: Request<Incoming>,
) -> Response<Empty<Bytes>> {
    let Ok(permit) = deliveries.try_acquire_owned() else {
        return empty(StatusCode::SERVICE_UNAVAILABLE);
    };
    let status = match read(request).await {
        Read::NotFound => StatusCode::NOT_FOUND,
        Read::TooLarge => StatusCode::PAYLOAD_TOO_LARGE,
        Read::Failed(error) => {
            log!("webhooks: could not read a request: {error:#}");
            StatusCode::BAD_REQUEST
        }
        Read::Request {
            path,
            request,
            body,
        } => match (runner.deliver_webhook(daemon, &path, request, &body, permit)).await {
            Ok(Delivered::Accepted) => StatusCode::ACCEPTED,
            Ok(Delivered::Refused) => StatusCode::NOT_FOUND,
            Err(error) => {
                log!("webhooks: {path}: {error:#}");
                StatusCode::INTERNAL_SERVER_ERROR
            }
        },
    };
    empty(status)
}

fn empty(status: StatusCode) -> Response<Empty<Bytes>> {
    let mut response = Response::new(Empty::new());
    *response.status_mut() = status;
    response
}

enum Read {
    /// The request's body as sent, which a signature covers.
    Request {
        path: String,
        request: WebhookRequest,
        body: Bytes,
    },
    NotFound,
    TooLarge,
    Failed(anyhow::Error),
}

async fn read(request: Request<Incoming>) -> Read {
    if request.method() != Method::POST {
        return Read::NotFound;
    }
    let (parts, body) = request.into_parts();
    let collected = tokio::time::timeout(BODY_READ_TIMEOUT, Limited::new(body, MAX_BODY).collect());
    let body = match collected.await {
        Ok(Ok(body)) => body.to_bytes(),
        Ok(Err(error)) if error.is::<http_body_util::LengthLimitError>() => return Read::TooLarge,
        Ok(Err(error)) => return Read::Failed(anyhow::anyhow!(error)),
        Err(elapsed) => return Read::Failed(anyhow::Error::new(elapsed).context("read the body")),
    };
    let headers = match headers(&parts.headers) {
        Ok(headers) => headers,
        Err(error) => return Read::Failed(error),
    };
    let query = (parts.uri.query())
        .map(|query| {
            form_urlencoded::parse(query.as_bytes())
                .into_owned()
                .collect()
        })
        .unwrap_or_default();
    Read::Request {
        path: parts.uri.path().to_owned(),
        request: WebhookRequest {
            headers,
            query,
            body: String::from_utf8_lossy(&body).into_owned(),
        },
        body,
    }
}

fn headers(headers: &HeaderMap) -> Result<Vec<(String, String)>> {
    (headers.iter())
        .map(|(name, value)| {
            let value = value.to_str().with_context(|| format!("header {name}"))?;
            Ok((name.as_str().to_owned(), value.to_owned()))
        })
        .collect()
}

#[cfg(test)]
mod tests;
