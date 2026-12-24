//! Docker and Podman both serve this API on a Unix socket, so reading what
//! containers use starts no process.
use std::{path::PathBuf, time::Duration};

use anyhow::{Context, Result, bail};
use http_body_util::{BodyExt, Empty};
use hyper::{Method, Request, StatusCode, body::Bytes, header::HOST};
use hyper_util::rt::TokioIo;
use serde::{Deserialize, de::DeserializeOwned};
use tokio::net::UnixStream;

use crate::env::Environment;
use shoal_core::host_readings::HostReadings;
use shoal_daemon_base::containers::RuntimeMode;
use shoal_protocol::containers::ContainerRuntime;

pub(super) mod sockets;

/// A sample waits eight seconds for every runtime.
const PING_LIMIT: Duration = Duration::from_secs(2);

/// A runtime whose info takes longer counts as rootful, so an API that stops
/// answering holds no poll of the runner up.
const INFO_LIMIT: Duration = Duration::from_secs(5);

pub(super) struct Engine {
    socket: PathBuf,
}

enum Ping {
    Answers,
    /// The socket accepted, but the API did not answer in time.
    Silent,
    Refused,
}

/// What looking for a runtime's API found.
pub(super) enum Reach {
    Answers(Engine),
    Absent,
    /// A socket accepts but its API does not answer.
    Silent,
}

impl Engine {
    pub(super) async fn reachable(
        runtime: ContainerRuntime,
        environment: &Environment,
        host: &HostReadings,
    ) -> Option<Self> {
        match Self::reach(runtime, environment, host).await {
            Reach::Answers(engine) => Some(engine),
            Reach::Absent | Reach::Silent => None,
        }
    }

    pub(super) async fn reach(
        runtime: ContainerRuntime,
        environment: &Environment,
        host: &HostReadings,
    ) -> Reach {
        let mut silent = false;
        for socket in sockets::candidates(runtime, environment, host).await {
            let engine = Self { socket };
            match engine.ping().await {
                Ping::Answers => return Reach::Answers(engine),
                Ping::Silent => silent = true,
                Ping::Refused => {}
            }
        }
        if silent { Reach::Silent } else { Reach::Absent }
    }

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

    async fn answers(&self) -> bool {
        matches!(self.ping().await, Ping::Answers)
    }

    /// A socket that accepts but never answers leaves time to run the
    /// commands. Only a socket that accepts counts as silent, as a
    /// socket-activated service's does while it starts: one nothing listens
    /// on, or that denies access, refuses.
    async fn ping(&self) -> Ping {
        let Ok(stream) = UnixStream::connect(&self.socket).await else {
            return Ping::Refused;
        };
        let ping = self.request_on(stream, Method::GET, "/_ping");
        match tokio::time::timeout(PING_LIMIT, ping).await {
            Ok(Ok((status, _))) if status.is_success() => Ping::Answers,
            Ok(_) => Ping::Refused,
            Err(_) => Ping::Silent,
        }
    }

    pub(super) async fn mode(&self) -> RuntimeMode {
        self.answered_mode().await.unwrap_or(RuntimeMode::Rootful)
    }

    /// None while the API's info does not answer.
    pub(super) async fn answered_mode(&self) -> Option<RuntimeMode> {
        #[derive(Deserialize)]
        #[serde(rename_all = "PascalCase")]
        struct Info {
            #[serde(default)]
            security_options: Option<Vec<String>>,
        }
        match tokio::time::timeout(INFO_LIMIT, self.get::<Info>("/info")).await {
            Ok(Ok(Some(info))) => Some(mode_of(&info.security_options.unwrap_or_default())),
            _ => None,
        }
    }

    pub(super) fn docker_host(&self) -> String {
        format!("unix://{}", self.socket.display())
    }

    /// None for a thing the runtime does not have, such as a container that
    /// has gone.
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

    /// A thing the runtime no longer has counts as deleted.
    pub(super) async fn delete(&self, path: &str) -> Result<()> {
        let (status, body) = (self.request(Method::DELETE, path).await)
            .with_context(|| format!("DELETE {path} on {}", self.socket.display()))?;
        match status {
            StatusCode::NOT_FOUND => Ok(()),
            status if status.is_success() => Ok(()),
            status => bail!("DELETE {path}: {status}: {}", message(&body)),
        }
    }

    async fn request(&self, method: Method, path: &str) -> Result<(StatusCode, Bytes)> {
        let stream = UnixStream::connect(&self.socket).await?;
        self.request_on(stream, method, path).await
    }

    async fn request_on(
        &self,
        stream: UnixStream,
        method: Method,
        path: &str,
    ) -> Result<(StatusCode, Bytes)> {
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

/// Docker and Podman both list `name=rootless` among their info's
/// `security_options` when they run rootless.
fn mode_of(security_options: &[String]) -> RuntimeMode {
    let rootless = (security_options.iter())
        .any(|option| option.split(',').any(|field| field == "name=rootless"));
    if rootless {
        RuntimeMode::Rootless
    } else {
        RuntimeMode::Rootful
    }
}

/// The API sends an error as `{"message": "..."}`.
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
