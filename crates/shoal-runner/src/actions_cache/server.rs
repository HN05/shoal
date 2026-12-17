//! The HTTP server that answers the cache proxy of each job's runner.
use std::{convert::Infallible, sync::Arc, time::Duration};

use anyhow::{Result, anyhow};
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::{
    Request, Response, StatusCode,
    body::{Bytes, Incoming},
    header::{CONTENT_TYPE, HeaderValue},
    server::conn::http1,
    service::service_fn,
};
use hyper_util::rt::{TokioIo, TokioTimer};
use serde_json::{Value, json};
use tokio::net::{TcpListener, TcpStream};

use super::{
    access::Denial,
    endpoint::{self, Endpoint},
    routes::{Route, route},
    signed::signed,
};
use crate::{Runner, daemon::Daemon, log, time::UnixTime};

mod job;
mod restore;
mod save;

type Body = BoxBody<Bytes, std::io::Error>;

/// How long a proxy may take to send a request's headers.
const READ_TIMEOUT: Duration = Duration::from_secs(30);

/// Serve the cache protocol to this machine's jobs until the daemon stops.
pub async fn run(runner: Arc<Runner>, daemon: Arc<dyn Daemon>) {
    let (listener, endpoint) = match listen(&runner).await {
        Ok(bound) => bound,
        Err(error) => {
            log!("actions cache: jobs get no cache: {error:#}");
            return;
        }
    };
    runner.actions_cache.publish(endpoint.clone());
    accept(&runner, &daemon, &endpoint, &listener).await;
}

/// Listen where the store says the server listened before, and keep where
/// it listens now.
async fn listen(runner: &Runner) -> Result<(TcpListener, Endpoint)> {
    let kept = endpoint::records::kept(&runner.store.state());
    let (listener, endpoint) = endpoint::bind(kept).await?;
    let listening = endpoint.clone();
    (runner.store)
        .write(move |tx| {
            endpoint::records::keep(tx, &listening);
            Ok(())
        })
        .await?;
    Ok((listener, endpoint))
}

async fn accept(
    runner: &Arc<Runner>,
    daemon: &Arc<dyn Daemon>,
    endpoint: &Endpoint,
    listener: &TcpListener,
) {
    loop {
        match listener.accept().await {
            Ok((stream, _)) => {
                let (runner, daemon) = (runner.clone(), daemon.clone());
                tokio::spawn(serve(runner, daemon, endpoint.clone(), stream));
            }
            Err(error) => {
                log!("actions cache: accept failed: {error}");
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
        }
    }
}

async fn serve(
    runner: Arc<Runner>,
    daemon: Arc<dyn Daemon>,
    endpoint: Endpoint,
    stream: TcpStream,
) {
    let service = service_fn(move |request| {
        let (runner, daemon, endpoint) = (runner.clone(), daemon.clone(), endpoint.clone());
        async move { Ok::<_, Infallible>(respond(&runner, &*daemon, &endpoint, request).await) }
    });
    let _ = http1::Builder::new()
        .timer(TokioTimer::new())
        .header_read_timeout(READ_TIMEOUT)
        .serve_connection(TokioIo::new(stream), service)
        .await;
}

/// A refusal or failure, with the status it answers.
struct Refusal(StatusCode, anyhow::Error);

impl<E: Into<anyhow::Error>> From<E> for Refusal {
    fn from(error: E) -> Self {
        Self(StatusCode::INTERNAL_SERVER_ERROR, error.into())
    }
}

fn refuse(status: StatusCode, message: &str) -> Refusal {
    Refusal(status, anyhow!("{message}"))
}

fn denied(denial: Denial) -> Refusal {
    match denial {
        Denial::NoEntry => refuse(StatusCode::NOT_FOUND, "no such entry"),
        Denial::NoSaveScope => refuse(StatusCode::FORBIDDEN, "a run on no ref saves no entry"),
        Denial::AnotherScope => refuse(StatusCode::FORBIDDEN, "the entry is another ref's"),
        Denial::Committed => refuse(StatusCode::CONFLICT, "the entry is committed"),
        Denial::Uploading => refuse(StatusCode::NOT_FOUND, "the entry is still uploading"),
    }
}

async fn respond(
    runner: &Runner,
    daemon: &dyn Daemon,
    endpoint: &Endpoint,
    request: Request<Incoming>,
) -> Response<Body> {
    match answer(runner, daemon, endpoint, request).await {
        Ok(response) => response,
        Err(Refusal(status, error)) => {
            if status.is_server_error() {
                log!("actions cache: {error:#}");
            }
            json_response(status, &json!({"error": format!("{error:#}")}))
        }
    }
}

async fn answer(
    runner: &Runner,
    daemon: &dyn Daemon,
    endpoint: &Endpoint,
    request: Request<Incoming>,
) -> Result<Response<Body>, Refusal> {
    let uri = request.uri();
    let route = route(request.method(), uri.path(), uri.query())
        .ok_or_else(|| refuse(StatusCode::NOT_FOUND, "no such route"))?;
    let signed_request = signed(request.headers(), UnixTime::now())
        .ok_or_else(|| refuse(StatusCode::FORBIDDEN, "the request is not signed"))?;
    let job = (runner
        .signed_job(daemon, &signed_request, &endpoint.secret)
        .await?)
        .ok_or_else(|| {
            refuse(
                StatusCode::FORBIDDEN,
                "no job of this machine signed the request",
            )
        })?;
    let signer = signed_request.signer;
    match route {
        Route::Find { keys, version } => restore::find(&job, &signer, &keys, &version).await,
        Route::Download(id) => restore::download(&job, id).await,
        Route::Reserve => save::reserve(&job, request.into_body()).await,
        Route::Upload(id) => save::upload(&job, id, request).await,
        Route::Commit(id) => save::commit(&job, id).await,
        Route::Clean => Ok(json_response(StatusCode::OK, &json!({}))),
    }
}

fn json_response(status: StatusCode, value: &Value) -> Response<Body> {
    let body = Full::new(Bytes::from(value.to_string())).map_err(|never| match never {});
    let mut response = Response::new(BodyExt::boxed(body));
    *response.status_mut() = status;
    response
        .headers_mut()
        .insert(CONTENT_TYPE, HeaderValue::from_static("application/json"));
    response
}

fn empty_response(status: StatusCode) -> Response<Body> {
    let mut response = Response::new(BodyExt::boxed(Empty::new().map_err(|never| match never {})));
    *response.status_mut() = status;
    response
}

async fn blocking<T: Send + 'static>(
    work: impl FnOnce() -> Result<T> + Send + 'static,
) -> Result<T> {
    tokio::task::spawn_blocking(work).await?
}

#[cfg(test)]
mod tests;
