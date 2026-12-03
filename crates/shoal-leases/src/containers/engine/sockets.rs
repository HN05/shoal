//! The Unix sockets on which a container runtime may serve its API to this
//! machine, found as its CLI finds the host it talks to.
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

use serde::Deserialize;
use sha2::{Digest as _, Sha256};

use crate::{env::Environment, fsutil::off_runtime};
use shoal_protocol::containers::ContainerRuntime;

/// The socket the Docker CLI talks to when nothing names another.
const DOCKER_SOCKET: &str = "/var/run/docker.sock";

/// The Docker context that stands for `DOCKER_HOST`, else [`DOCKER_SOCKET`].
const DEFAULT_CONTEXT: &str = "default";

/// The machine `podman machine init` creates when given no name.
#[cfg(target_os = "macos")]
const PODMAN_MACHINE: &str = "podman-machine-default";

/// The sockets of `runtime`, in the order to try them, given the daemon's
/// `environment`. None where the CLI talks to a host only it reaches, such
/// as one over SSH or TCP.
pub(super) async fn candidates(
    runtime: ContainerRuntime,
    environment: &Environment,
) -> Vec<PathBuf> {
    match runtime {
        ContainerRuntime::Docker => docker(environment).await.into_iter().collect(),
        ContainerRuntime::Podman => podman(environment),
    }
}

/// The socket of the host the Docker CLI talks to, reading its config and
/// its contexts where the environment names no host.
async fn docker(environment: &Environment) -> Option<PathBuf> {
    let config_dir = docker_config_dir(environment);
    let config = match &config_dir {
        Some(dir) => read(dir.join("config.json")).await,
        None => None,
    };
    let host = match docker_host(environment, config.as_deref()) {
        DockerHost::Url(url) => url,
        DockerHost::Context(name) => {
            let meta = (config_dir?.join("contexts/meta"))
                .join(context_directory(&name))
                .join("meta.json");
            context_host(&read(meta).await?)?
        }
    };
    unix_socket(&host)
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

/// Where the Docker CLI looks for its host.
#[derive(Debug, PartialEq)]
enum DockerHost {
    /// A host's URL, such as `unix:///var/run/docker.sock`.
    Url(String),
    /// A context other than the default, which names its host.
    Context(String),
}

/// Where the Docker CLI looks for its host, by its precedence:
/// `DOCKER_HOST`, `DOCKER_CONTEXT`, then the current context of its
/// `config`, the text of its `config.json`.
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
        _ => DockerHost::Url(format!("unix://{DOCKER_SOCKET}")),
    }
}

/// The context a Docker CLI `config.json` selects.
fn current_context(config: &str) -> Option<String> {
    #[derive(Deserialize)]
    struct Config {
        #[serde(rename = "currentContext")]
        current_context: Option<String>,
    }
    let config: Config = serde_json::from_str(config).ok()?;
    config.current_context.filter(|context| !context.is_empty())
}

/// The directory of context `name` under `contexts/meta`, which the Docker
/// CLI names by the SHA-256 of the name.
fn context_directory(name: &str) -> String {
    let digest = Sha256::digest(name.as_bytes());
    digest.iter().map(|byte| format!("{byte:02x}")).collect()
}

/// The Docker host a context's `meta.json` names.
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

/// The sockets Podman's API may be on: `CONTAINER_HOST`, else its service's
/// for this user on Linux, or its default machine's on macOS. None where
/// `CONTAINER_CONNECTION` names a connection, which only the CLI reads.
fn podman(environment: &Environment) -> Vec<PathBuf> {
    if let Some(host) = environment.nonempty("CONTAINER_HOST") {
        return unix_socket(host).into_iter().collect();
    }
    if environment.is_nonempty("CONTAINER_CONNECTION") {
        return Vec::new();
    }
    podman_defaults(environment)
}

#[cfg(not(target_os = "macos"))]
fn podman_defaults(environment: &Environment) -> Vec<PathBuf> {
    let runtime_dir = environment.var_os("XDG_RUNTIME_DIR");
    (runtime_dir.filter(|dir| !dir.is_empty()))
        .map(|dir| Path::new(dir).join("podman/podman.sock"))
        .into_iter()
        .collect()
}

/// Podman 5 serves a machine's API under the temporary directory, and
/// Podman 4 under its data directory.
#[cfg(target_os = "macos")]
fn podman_defaults(environment: &Environment) -> Vec<PathBuf> {
    let mut sockets = Vec::new();
    if let Some(tmp) = environment.var_os("TMPDIR").filter(|dir| !dir.is_empty()) {
        let name = format!("{PODMAN_MACHINE}-api.sock");
        sockets.push(Path::new(tmp).join("podman").join(name));
    }
    if let Ok(home) = environment.home() {
        let machines = home.join(".local/share/containers/podman/machine");
        sockets.push(machines.join(PODMAN_MACHINE).join("podman.sock"));
        sockets.push(machines.join("qemu/podman.sock"));
    }
    sockets
}

/// The socket a host URL names, where it is `unix://<path>`.
fn unix_socket(url: &str) -> Option<PathBuf> {
    let path = url.strip_prefix("unix://")?;
    (!path.is_empty()).then(|| PathBuf::from(path))
}

/// The text of the file at `path`, or none where it cannot be read.
async fn read(path: PathBuf) -> Option<String> {
    let read = move || Ok(std::fs::read_to_string(path).ok());
    off_runtime::run(read).await.ok().flatten()
}

#[cfg(test)]
mod tests;
