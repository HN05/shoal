//! The hub's HTTP listener on `[machine.hub] listen`. It handles no TLS,
//! which a proxy or tunnel in front of it provides.
use shoal_daemon_base::notifications::About;
use shoal_protocol::alerts::AlertKind;
use std::{
    convert::Infallible,
    net::SocketAddr,
    sync::{Arc, Mutex},
    time::Duration,
};

use anyhow::{Context as _, Result};
use http_body_util::{BodyExt as _, Empty};
use hyper::{
    Method, Request, Response, StatusCode,
    body::Incoming,
    header::{self, HeaderValue},
    service::service_fn,
};
use hyper_util::{
    rt::{TokioExecutor, TokioIo, TokioTimer},
    server::conn::auto,
};
use serde_json::Value;
use shoal_protocol::hub::{Listener, link::PATH, pairing::INSTALL_PATH};
use tokio::{
    net::{TcpListener, TcpStream},
    sync::{Notify, OwnedSemaphorePermit, Semaphore},
};
use tokio_tungstenite::{
    WebSocketStream,
    tungstenite::{handshake::derive_accept_key, protocol::Role},
};

use super::{
    accept::Over,
    app_servers::Body,
    transport::{self, Channel},
};
use crate::{Hub, daemon::Daemon, log};

/// How long a client may take to send a request's headers, and then the
/// request that opens its link; and how long an HTTP/2 client has to answer
/// a ping.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// The most connections the listener serves at once; more wait.
const MAX_CONNECTIONS: usize = 256;

/// Where the listener is bound, or why it is not, none while the daemon is
/// not the hub.
#[derive(Default)]
pub(super) struct Bound(Mutex<Option<Result<SocketAddr, String>>>);

/// Serve the listener while this daemon is the hub, until the daemon stops.
pub(super) async fn run(hub: Arc<Hub>, daemon: Arc<dyn Daemon>) {
    let mut reloaded = hub.config.watch();
    let connections = Arc::new(Semaphore::new(MAX_CONNECTIONS));
    let mut listening: Option<(SocketAddr, TcpListener)> = None;
    loop {
        let wanted = hub
            .hub_settings(&*daemon)
            .filter(|hub| hub.enabled)
            .map(|hub| hub.listen);
        if listening.as_ref().map(|(address, _)| *address) != wanted || listening.is_none() {
            listening = None;
            if let Some(address) = wanted {
                listening = hub
                    .bind_hub(&*daemon, address)
                    .await
                    .map(|listener| (address, listener));
            } else {
                *hub.listener.0.lock().unwrap() = None;
                // An admission registers its link before it reads the role
                // again, so one admitted meanwhile either ends here or
                // finds the role gone.
                hub.links.stop_all();
            }
        }
        let listener = listening.as_ref().map(|(_, listener)| listener);
        tokio::select! {
            _ = reloaded.changed() => {}
            () = accept(&hub, &daemon, &connections, listener) => {}
        }
        reloaded.borrow_and_update();
    }
}

impl Hub {
    /// A listener on `address`, none when it cannot bind, which the user
    /// hears of.
    async fn bind_hub(&self, daemon: &dyn Daemon, address: SocketAddr) -> Option<TcpListener> {
        let bound = TcpListener::bind(address)
            .await
            .and_then(|listener| Ok((listener.local_addr()?, listener)));
        let (state, listener) = match bound {
            Ok((local, listener)) => {
                log!("hub: listening on {local}");
                (Ok(local), Some(listener))
            }
            Err(error) => {
                let message = format!(
                    "Shoal could not listen for the hub's members on {address}: {error}; change [machine.hub] listen and run shoal config reload"
                );
                log!("hub: {message}");
                (self.notify(
                    daemon,
                    About::named(None),
                    AlertKind::EnvironmentProblem,
                    message.clone(),
                ))
                .await;
                (Err(message), None)
            }
        };
        *self.listener.0.lock().unwrap() = Some(state);
        listener
    }

    /// The hub's listener as members see it: the address it is bound to and
    /// the URL it advertises.
    pub(crate) fn hub_listener(&self, daemon: &dyn Daemon) -> Listener {
        let settings = self.hub_settings(daemon).unwrap_or_default();
        let bound = self.listener.0.lock().unwrap().clone();
        let (address, error) = match bound {
            Some(Ok(address)) => (Some(address), None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, Some("the hub's listener has not started".into())),
        };
        Listener {
            address,
            url: settings.advertised(address.unwrap_or(settings.listen)),
            error,
        }
    }

    /// Take the link a member opens on `channel` with its first message.
    async fn open_listener_link(self: &Arc<Self>, daemon: &Arc<dyn Daemon>, mut channel: Channel) {
        let first = tokio::time::timeout(READ_TIMEOUT, channel.expect::<Value>()).await;
        let opening = match first {
            Ok(Ok(first)) => opening(first),
            Ok(Err(error)) => Err(error),
            Err(_) => Err(anyhow::anyhow!(
                "no opening within {}s",
                READ_TIMEOUT.as_secs()
            )),
        };
        match opening {
            Ok((protocol, hello)) => {
                self.accept_member(daemon, channel, protocol, hello, Over::Listener)
                    .await
            }
            Err(error) => {
                let error = super::shown(&format!("{error:#}"));
                log!("hub: a listener connection opened no link: {error}")
            }
        }
    }
}

/// The protocol and hello of the request that opens a link, read without
/// the rest of its shape, which a member of another release may change.
fn opening(mut request: Value) -> Result<(u32, Value)> {
    let protocol = (request["protocol"].as_u64())
        .and_then(|protocol| u32::try_from(protocol).ok())
        .context("the opening request names no protocol")?;
    let hello = (request.get_mut("method"))
        .and_then(|method| method.get_mut("hub_link"))
        .map(Value::take)
        .filter(|hello| !hello.is_null())
        .context("the opening request opens no hub link")?;
    Ok((protocol, hello))
}

/// Serve each connection to `listener`, holding one of the `connections`
/// permits each; none never accepts.
async fn accept(
    hub: &Arc<Hub>,
    daemon: &Arc<dyn Daemon>,
    connections: &Arc<Semaphore>,
    listener: Option<&TcpListener>,
) {
    let Some(listener) = listener else {
        return std::future::pending().await;
    };
    loop {
        let permit = connections
            .clone()
            .acquire_owned()
            .await
            .expect("never closed");
        match listener.accept().await {
            Ok((stream, _)) => {
                tokio::spawn(serve(hub.clone(), daemon.clone(), stream, Arc::new(permit)));
            }
            Err(error) => {
                log!("hub: accept failed: {error}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

/// Answer the requests on `stream`, in HTTP/1.1 or HTTP/2, until it closes
/// or upgrades, holding `permit` until then and through the link an upgrade
/// carries.
pub async fn serve(
    hub: Arc<Hub>,
    daemon: Arc<dyn Daemon>,
    stream: TcpStream,
    permit: Arc<OwnedSemaphorePermit>,
) {
    let requested = Arc::new(Notify::new());
    let service = service_fn({
        let requested = requested.clone();
        move |request| {
            requested.notify_one();
            let (hub, daemon, permit) = (hub.clone(), daemon.clone(), permit.clone());
            async move { Ok::<_, Infallible>(respond(hub, daemon, request, permit).await) }
        }
    });
    let builder = builder();
    let connection = builder.serve_connection_with_upgrades(TokioIo::new(stream), service);
    tokio::select! {
        _ = connection => {}
        () = unrequested(&requested) => {}
    }
}

/// The listener's protocols: HTTP/1.1, whose upgrades carry links, and
/// HTTP/2 without TLS, which a proxy may speak to it.
fn builder() -> auto::Builder<TokioExecutor> {
    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(READ_TIMEOUT);
    // The pings end a connection whose client went away, which no read
    // timeout of HTTP/2's would.
    builder
        .http2()
        .timer(TokioTimer::new())
        .keep_alive_interval(READ_TIMEOUT)
        .keep_alive_timeout(READ_TIMEOUT);
    builder
}

/// Wait until `READ_TIMEOUT` passes before `requested` names a request, and
/// forever once one does. Neither telling the protocols apart nor HTTP/2
/// times out a client that sends nothing, so this ends its connection.
async fn unrequested(requested: &Notify) {
    if tokio::time::timeout(READ_TIMEOUT, requested.notified())
        .await
        .is_ok()
    {
        std::future::pending().await
    }
}

/// The response to `request`: a WebSocket upgrade at the link's path, whose
/// link a task then serves, the installer at its path, the server's under a
/// forwarded path prefix, and `404` for anything else.
async fn respond(
    hub: Arc<Hub>,
    daemon: Arc<dyn Daemon>,
    request: Request<Incoming>,
    permit: Arc<OwnedSemaphorePermit>,
) -> Response<Body> {
    if request.uri().path() == PATH {
        return open_link(hub, daemon, request, permit);
    }
    if request.uri().path() == INSTALL_PATH && request.method() == Method::GET {
        return super::installer::response();
    }
    let forwarded = (hub.hub_settings(&*daemon)).and_then(|hub| {
        hub.forwarded(request.uri().path())
            .map(|(_, address)| address)
    });
    match forwarded {
        Some(address) => hub.forward_to_server(request, address, permit).await,
        None => status(StatusCode::NOT_FOUND),
    }
}

/// The response to `request` at the link's path: a WebSocket upgrade, whose
/// link a task then serves, and `404` for anything else.
fn open_link(
    hub: Arc<Hub>,
    daemon: Arc<dyn Daemon>,
    request: Request<Incoming>,
    permit: Arc<OwnedSemaphorePermit>,
) -> Response<Body> {
    let key = request.headers().get(header::SEC_WEBSOCKET_KEY).cloned();
    let upgrades = request
        .headers()
        .get(header::UPGRADE)
        .is_some_and(|upgrade| upgrade.as_bytes().eq_ignore_ascii_case(b"websocket"));
    let (Some(key), true) = (key, upgrades) else {
        return status(StatusCode::NOT_FOUND);
    };
    tokio::spawn(async move {
        match hyper::upgrade::on(request).await {
            Ok(upgraded) => {
                let socket = TokioIo::new(upgraded);
                let socket = WebSocketStream::from_raw_socket(
                    socket,
                    Role::Server,
                    Some(transport::websocket_limits()),
                )
                .await;
                hub.open_listener_link(&daemon, Channel::websocket(socket))
                    .await;
                drop(permit);
            }
            Err(error) => log!("hub: a WebSocket upgrade failed: {error}"),
        }
    });
    let mut response = status(StatusCode::SWITCHING_PROTOCOLS);
    let headers = response.headers_mut();
    headers.insert(header::CONNECTION, HeaderValue::from_static("Upgrade"));
    headers.insert(header::UPGRADE, HeaderValue::from_static("websocket"));
    let accept = derive_accept_key(key.as_bytes());
    headers.insert(
        header::SEC_WEBSOCKET_ACCEPT,
        HeaderValue::from_str(&accept).expect("base64 is a valid header value"),
    );
    response
}

fn status(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(Empty::new().map_err(|never| match never {}).boxed());
    *response.status_mut() = status;
    response
}

#[cfg(test)]
pub(crate) mod tests;
