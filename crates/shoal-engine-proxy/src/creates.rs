use anyhow::{Context, Result};
use hyper::Method;
use serde::Deserialize;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Created {
    pub containers: Vec<String>,
    pub volumes: Vec<String>,
    pub networks: Vec<String>,
}

impl Created {
    pub fn is_empty(&self) -> bool {
        self.containers.is_empty() && self.volumes.is_empty() && self.networks.is_empty()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Create {
    Container,
    Volume,
    Network,
}

impl Create {
    /// The create a request with `method` to `path` makes, if any. The path
    /// may start with the API version, as in `/v1.43/containers/create`.
    pub(crate) fn of(method: &Method, path: &str) -> Option<Self> {
        if method != Method::POST {
            return None;
        }
        let path = unversioned(path);
        match path {
            "/containers/create" => Some(Self::Container),
            "/volumes/create" => Some(Self::Volume),
            "/networks/create" => Some(Self::Network),
            _ => None,
        }
    }

    /// What the request with `query` and `body` names, which the runtime
    /// creates unless it refuses the request. A container's named volumes
    /// count, since the runtime creates a missing one with the container.
    pub(crate) fn named(self, query: Option<&str>, body: &[u8]) -> Result<Created> {
        match self {
            Self::Container => {
                let request: ContainerCreate =
                    serde_json::from_slice(body).context("read a container create")?;
                Ok(Created {
                    containers: query_name(query).into_iter().collect(),
                    volumes: request.host_config.unwrap_or_default().volumes(),
                    networks: Vec::new(),
                })
            }
            Self::Volume => {
                let request: NamedCreate =
                    serde_json::from_slice(body).context("read a volume create")?;
                Ok(Created {
                    volumes: request
                        .name
                        .into_iter()
                        .filter(|name| !name.is_empty())
                        .collect(),
                    ..Created::default()
                })
            }
            Self::Network => {
                let request: NamedCreate =
                    serde_json::from_slice(body).context("read a network create")?;
                Ok(Created {
                    networks: request.name.into_iter().collect(),
                    ..Created::default()
                })
            }
        }
    }

    /// Whether the runtime names what the request creates, as for a
    /// container without `name` or a volume without `Name`, so only its
    /// answer says what it made.
    pub(crate) fn names_itself(self, named: &Created) -> bool {
        match self {
            Self::Container => named.containers.is_empty(),
            Self::Volume => named.volumes.is_empty(),
            Self::Network => false,
        }
    }

    /// What the runtime's answer `body` to a successful create says it
    /// made.
    pub(crate) fn answered(self, body: &[u8]) -> Result<Created> {
        match self {
            Self::Container => {
                let answer: CreatedContainer =
                    serde_json::from_slice(body).context("read the runtime's created container")?;
                Ok(Created {
                    containers: vec![answer.id],
                    ..Created::default()
                })
            }
            Self::Volume => {
                let answer: CreatedVolume =
                    serde_json::from_slice(body).context("read the runtime's created volume")?;
                Ok(Created {
                    volumes: vec![answer.name],
                    ..Created::default()
                })
            }
            Self::Network => Ok(Created::default()),
        }
    }
}

fn unversioned(path: &str) -> &str {
    let Some(rest) = path.strip_prefix("/v") else {
        return path;
    };
    let version_end = rest.find('/').unwrap_or(rest.len());
    let (version, rest) = rest.split_at(version_end);
    let numeric = !version.is_empty() && version.chars().all(|c| c.is_ascii_digit() || c == '.');
    if numeric { rest } else { path }
}

fn query_name(query: Option<&str>) -> Option<String> {
    let pairs = form_urlencoded::parse(query.unwrap_or_default().as_bytes());
    let mut names = pairs.filter(|(key, _)| key == "name");
    names.find_map(|(_, name)| (!name.is_empty()).then(|| name.into_owned()))
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct ContainerCreate {
    #[serde(default)]
    host_config: Option<HostConfig>,
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "PascalCase")]
struct HostConfig {
    #[serde(default)]
    binds: Option<Vec<String>>,
    #[serde(default)]
    mounts: Option<Vec<Mount>>,
}

impl HostConfig {
    /// The named volumes the binds and mounts name. A bind's source is a
    /// volume's name unless it is a path of the host.
    fn volumes(self) -> Vec<String> {
        let binds = (self.binds.unwrap_or_default().into_iter())
            .filter_map(|bind| bind.split(':').next().map(str::to_owned))
            .filter(|source| !source.is_empty() && !source.starts_with('/'));
        let mounts = (self.mounts.unwrap_or_default().into_iter())
            .filter(|mount| mount.kind == "volume")
            .filter_map(|mount| mount.source)
            .filter(|source| !source.is_empty());
        binds.chain(mounts).collect()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct Mount {
    #[serde(rename = "Type", default)]
    kind: String,
    #[serde(default)]
    source: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "PascalCase")]
struct NamedCreate {
    #[serde(default)]
    name: Option<String>,
}

#[derive(Deserialize)]
struct CreatedContainer {
    #[serde(rename = "Id")]
    id: String,
}

#[derive(Deserialize)]
struct CreatedVolume {
    #[serde(rename = "Name")]
    name: String,
}

#[cfg(test)]
mod tests;
