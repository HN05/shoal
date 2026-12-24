//! The sockets are found as each runtime's CLI finds the host it talks to.
use std::{collections::HashMap, path::PathBuf};

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::{env::Environment, fsutil::off_runtime};
use shoal_core::host_readings::HostReadings;
use shoal_protocol::containers::ContainerRuntime;

/// The socket the Docker CLI talks to when nothing names another.
const DOCKER_SOCKET: &str = "/var/run/docker.sock";

/// The Docker context that stands for `DOCKER_HOST`, else [`DOCKER_SOCKET`].
const DEFAULT_CONTEXT: &str = "default";

/// None where the CLI talks to a host only it reaches, such as one over SSH
/// or TCP. A fixed host has only the sockets that `environment` names, and
/// none of the machine's defaults.
pub(super) async fn candidates(
    runtime: ContainerRuntime,
    environment: &Environment,
    host: &HostReadings,
) -> Vec<PathBuf> {
    match runtime {
        ContainerRuntime::Docker => docker(environment, host).await.into_iter().collect(),
        ContainerRuntime::Podman => podman(environment, host).await,
    }
}

async fn docker(environment: &Environment, host: &HostReadings) -> Option<PathBuf> {
    let config_dir = docker_config_dir(environment);
    let config = match &config_dir {
        Some(dir) => read(dir.join("config.json")).await,
        None => None,
    };
    let url = match docker_host(environment, config.as_deref()) {
        DockerHost::Default => return host.read(|| Some(DOCKER_SOCKET.into()), None),
        DockerHost::Url(url) => url,
        DockerHost::Context(name) => {
            let meta = (config_dir?.join("contexts/meta"))
                .join(context_directory(&name))
                .join("meta.json");
            context_host(&read(meta).await?)?
        }
    };
    unix_socket(&url)
}

/// The Docker CLI's config directory: `DOCKER_CONFIG`, else `~/.docker`.
fn docker_config_dir(environment: &Environment) -> Option<PathBuf> {
    match environment
        .var_os("DOCKER_CONFIG")
        .filter(|dir| !dir.is_empty())
    {
        Some(dir) => Some(dir.into()),
        None => Some(environment.home().ok()?.join(".docker")),
    }
}

#[derive(Debug, PartialEq)]
enum DockerHost {
    /// [`DOCKER_SOCKET`].
    Default,
    Url(String),
    Context(String),
}

/// The Docker CLI's precedence: `DOCKER_HOST`, `DOCKER_CONTEXT`, then the
/// current context of its `config.json`.
fn docker_host(environment: &Environment, config: Option<&str>) -> DockerHost {
    if let Some(host) = environment.nonempty("DOCKER_HOST") {
        return DockerHost::Url(host.to_owned());
    }
    let context = match environment.nonempty("DOCKER_CONTEXT") {
        Some(context) => Some(context.to_owned()),
        None => config.and_then(current_context),
    };
    match context {
        Some(context) if context != DEFAULT_CONTEXT => DockerHost::Context(context),
        _ => DockerHost::Default,
    }
}

fn current_context(config: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(rename = "currentContext")]
        current_context: Option<String>,
    }
    let config: Config = serde_json::from_str(config).ok()?;
    config.current_context.filter(|context| !context.is_empty())
}

/// The Docker CLI names a context's directory under `contexts/meta` by the
/// SHA-256 of its name.
fn context_directory(name: &str) -> String {
    hex::encode(Sha256::digest(name.as_bytes()))
}

fn context_host(meta: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Meta {
        #[serde(rename = "Endpoints")]
        endpoints: HashMap<String, Endpoint>,
    }
    #[derive(Deserialize)]
    struct Endpoint {
        #[serde(rename = "Host")]
        host: Option<String>,
    }
    let mut meta: Meta = serde_json::from_str(meta).ok()?;
    meta.endpoints.remove("docker")?.host
}

/// `CONTAINER_HOST`, else Podman's service for this user on Linux, or its
/// default machine's on macOS. None where `CONTAINER_CONNECTION` names a
/// connection, which only the CLI reads.
async fn podman(environment: &Environment, host: &HostReadings) -> Vec<PathBuf> {
    if let Some(url) = environment.nonempty("CONTAINER_HOST") {
        return unix_socket(url).into_iter().collect();
    }
    if environment.is_nonempty("CONTAINER_CONNECTION") || !host.follows_machine() {
        return Vec::new();
    }
    podman_defaults(environment).await
}

/// None when `containers.conf` puts the CLI in remote mode, or may.
#[cfg(not(target_os = "macos"))]
async fn podman_defaults(environment: &Environment) -> Vec<PathBuf> {
    if remote::configured(environment).await != Some(false) {
        return Vec::new();
    }
    let runtime_dir = environment.var_os("XDG_RUNTIME_DIR");
    (runtime_dir.filter(|dir| !dir.is_empty()))
        .map(|dir| PathBuf::from(dir).join("podman/podman.sock"))
        .into_iter()
        .collect()
}

#[cfg(target_os = "macos")]
async fn podman_defaults(environment: &Environment) -> Vec<PathBuf> {
    machine::sockets(environment).await
}

fn unix_socket(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("unix://")?;
    (!path.is_empty()).then(|| PathBuf::from(path))
}

async fn read(path: PathBuf) -> Option<String> {
    let read = move || Ok(std::fs::read_to_string(path).ok());
    off_runtime::run(read).await.ok().flatten()
}

#[cfg(any(target_os = "macos", test))]
mod machine;
#[cfg(any(not(target_os = "macos"), test))]
mod remote;
#[cfg(test)]
mod tests;
