//! Requests to the Docker Engine API that Docker and Podman both serve on a
//! Unix socket, so reading what containers use starts no process.
use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use http_body_util::{BodyExt, Empty};
use hyper::{Method, Request, StatusCode, body::Bytes, header::HOST};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::net::UnixStream;

use crate::env::Environment;
use shoal_daemon_base::containers::RuntimeMode;
use shoal_protocol::containers::ContainerRuntime;

pub(super) mod sockets;

/// How long a socket may take to answer before the runtime counts as
/// serving no API there. A sample waits eight seconds for every runtime.
const PING_LIMIT: Duration = Duration::from_secs(2);

/// How long the runtime's info may take before Shoal counts the runtime as
/// rootful, so an API that stops answering holds no poll of the runner up.
const INFO_LIMIT: Duration = Duration::from_secs(5);

/// A runtime's API on the socket that answered.
pub(super) struct Engine {
    socket: PathBuf,
}

impl Engine {
    /// The API of `runtime` on the first of its sockets that answers, or
    /// none when it serves none this machine reaches, such as a remote host
    /// or a Podman without its service.
    pub(super) async fn reachable(
        runtime: ContainerRuntime,
        environment: &Environment,
    ) -> Option<Self> {
        for socket in sockets::candidates(runtime, environment).await {
            let engine = Self { socket };
            if engine.answers().await {
                return Some(engine);
            }
        }
        None
    }

    /// The API that `docker_host` names, which fails unless it answers.
    pub(super) async fn at(docker_host: &str) -> Result<Self> {
        let socket = (docker_host.strip_prefix("unix://"))
            .with_context(|| format!("{docker_host} names no Unix socket"))?;
        let engine = Self {
            socket: PathBuf::from(socket),
        };
        if !engine.answers().await {
            bail!("the container API at {docker_host} does not answer");
        }
        Ok(engine)
    }

    /// Whether the API answers its ping within [`PING_LIMIT`], so a socket
    /// that accepts but never answers leaves time to run the commands.
    async fn answers(&self) -> bool {
        let ping = tokio::time::timeout(PING_LIMIT, self.request(Method::GET, "/_ping")).await;
        matches!(ping, Ok(Ok((status, _))) if status.is_success())
    }

    /// Whom the runtime's containers run as, by the security options its
    /// info lists. One whose info cannot be read within [`INFO_LIMIT`]
    /// counts as rootful.
    pub(super) async fn mode(&self) -> RuntimeMode {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Info {
            #[serde(default)]
            security_options: Option<Vec<String>>,
        }
        match tokio::time::timeout(INFO_LIMIT, self.get::<Info>("/info")).await {
            Ok(Ok(Some(info))) => mode_of(&info.security_options.unwrap_or_default()),
            _ => RuntimeMode::Rootful,
        }
    }

    /// The `DOCKER_HOST` that names this API.
    pub(super) fn docker_host(&self) -> String {
        format!("unix://{}", self.socket.display())
    }

    /// The JSON answer to `GET path`, or none for a thing the runtime does
    /// not have, such as a container that has gone.
    pub(super) async fn get<T: DeserializeOwned>(&self, path: &str) -> Result<Option<T>> {
        let (status, body) = (self.request(Method::GET, path).await)
            .with_context(|| format!("GET {path} on {}", self.socket.display()))?;
        match status {
            StatusCode::NOT_FOUND => Ok(None),
            status if status.is_success() => {
                (serde_json::from_slice(&body).map(Some)).with_context(|| format!("GET {path}"))
            }
            status => bail!("GET {path}: {status}: {}", message(&body)),
        }
    }

    /// `DELETE path`; a thing the runtime no longer has counts as deleted.
    pub(super) async fn delete(&self, path: &str) -> Result<()> {
        let (status, body) = (self.request(Method::DELETE, path).await)
            .with_context(|| format!("DELETE {path} on {}", self.socket.display()))?;
        match status {
            StatusCode::NOT_FOUND => Ok(()),
            status if status.is_success() => Ok(()),
            status => bail!("DELETE {path}: {status}: {}", message(&body)),
        }
    }

    /// The status and body of the answer to `method path`, on a connection
    /// of its own.
    async fn request(&self, method: Method, path: &str) -> Result<(StatusCode, Bytes)> {
        let stream = UnixStream::connect(&self.socket).await?;
        let (mut sender, connection) =
            hyper::client::conn::http1::handshake(TokioIo::new(stream)).await?;
        // The connection ends once `sender` drops, so it outlives no
        // request, even one whose caller gave up.
        tokio::spawn(connection);
        // The API ignores the host, but HTTP/1.1 requires one.
        let request = Request::builder()
            .method(method)
            .uri(path)
            .header(HOST, "localhost")
            .body(Empty::<Bytes>::new())?;
        let response = sender.send_request(request).await?;
        let status = response.status();
        Ok((status, response.into_body().collect().await?.to_bytes()))
    }
}

/// The mode a runtime runs in by its info's `security_options`, such as
/// `name=seccomp,profile=builtin`: Docker and Podman both list
/// `name=rootless` when they run rootless.
fn mode_of(security_options: &[String]) -> RuntimeMode {
    let rootless = (security_options.iter())
        .any(|option| option.split(',').any(|field| field == "name=rootless"));
    if rootless {
        RuntimeMode::Rootless
    } else {
        RuntimeMode::Rootful
    }
}

/// The message of an error answer, which the API sends as
/// `{"message": "..."}`.
fn message(body: &[u8]) -> String {
    #[derive(Deserialize)]
    struct Error {
        message: String,
    }
    match serde_json::from_slice::<Error>(body) {
        Ok(error) => error.message,
        Err(_) => String::from_utf8_lossy(body).trim().to_owned(),
    }
}

#[cfg(test)]
mod tests;
