#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ContainerUsage {
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    /// What they swapped out and their active page cache, which their removal
    /// frees no RAM of.
    pub outlasting_bytes: u64,
}

impl ContainerUsage {
    #[must_use]
    pub fn plus(&self, other: &Self) -> Self {
        Self {
            cpu_percent: self.cpu_percent + other.cpu_percent,
            memory_bytes: self.memory_bytes.saturating_add(other.memory_bytes),
            outlasting_bytes: self.outlasting_bytes.saturating_add(other.outlasting_bytes),
        }
    }
}

pub const JOB_SPACE_LABEL: &str = "shoal.space";
pub const JOB_DAEMON_LABEL: &str = "shoal.daemon";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerOwner(String);

impl ContainerOwner {
    pub fn of_state(state: &std::path::Path) -> Self {
        Self(state.display().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    pub fn job_labels(&self, space: &shoal_ids::space_ids::SpaceId) -> Vec<(String, String)> {
        vec![
            (JOB_SPACE_LABEL.to_owned(), space.to_string()),
            (JOB_DAEMON_LABEL.to_owned(), self.0.clone()),
        ]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRuntime {
    pub runtime: shoal_protocol::containers::ContainerRuntime,
    pub docker_host: String,
    pub mode: RuntimeMode,
}

impl JobRuntime {
    pub fn cli_argv(&self) -> Vec<String> {
        use shoal_protocol::containers::ContainerRuntime;
        let host_flag = match self.runtime {
            ContainerRuntime::Docker => "--host",
            ContainerRuntime::Podman => "--url",
        };
        let program = self.runtime.as_str();
        vec![program.into(), host_flag.into(), self.docker_host.clone()]
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeAnswer {
    Serves(JobRuntime),
    Absent,
    /// A runtime's socket exists, but its API did not answer in time, as while
    /// Podman's socket-activated service starts.
    Unanswered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceContainerJobs {
    Runs,
    RunsNone,
    Unanswered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum NoWorkspaceContainers {
    NoRuntime,
    NotLinux,
    Rootful,
}

impl std::fmt::Display for NoWorkspaceContainers {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NoRuntime => "no container runtime serves its API on this machine",
            Self::NotLinux => "only Linux runs a workspace's steps in containers",
            Self::Rootful => {
                "the container runtime runs as root, so the files a job wrote in its workspace \
                 would be root's"
            }
        })
    }
}

impl NoWorkspaceContainers {
    pub fn owner_step(self) -> Option<&'static str> {
        match self {
            Self::Rootful => Some("Run Docker or Podman rootless"),
            Self::NoRuntime | Self::NotLinux => None,
        }
    }
}

impl std::error::Error for NoWorkspaceContainers {}

/// Only a rootless runtime makes the files a container's root writes the
/// user's, and Docker Desktop's bind mounts through its VM make a large build
/// tree slow.
pub fn workspace_containers(
    os: &str,
    runtime: Option<&JobRuntime>,
) -> Result<(), NoWorkspaceContainers> {
    let runtime = runtime.ok_or(NoWorkspaceContainers::NoRuntime)?;
    workspace_containers_on(os)?;
    match runtime.mode {
        RuntimeMode::Rootless => Ok(()),
        RuntimeMode::Rootful => Err(NoWorkspaceContainers::Rootful),
    }
}

pub fn workspace_containers_on(os: &str) -> Result<(), NoWorkspaceContainers> {
    match os {
        "linux" => Ok(()),
        _ => Err(NoWorkspaceContainers::NotLinux),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeMode {
    Rootful,
    Rootless,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobContainerHosts {
    pub running: std::collections::BTreeSet<String>,
    pub ended: std::collections::BTreeSet<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobContainerRemoval {
    pub containers: Vec<String>,
    pub volumes: Vec<String>,
    pub networks: Vec<String>,
}

impl JobContainerRemoval {
    pub fn is_empty(&self) -> bool {
        self.containers.is_empty() && self.volumes.is_empty() && self.networks.is_empty()
    }

    #[must_use]
    pub fn merged(mut self, other: Self) -> Self {
        for (list, more) in [
            (&mut self.containers, other.containers),
            (&mut self.volumes, other.volumes),
            (&mut self.networks, other.networks),
        ] {
            list.extend(more);
            list.sort();
            list.dedup();
        }
        self
    }
}

impl From<shoal_protocol::containers::JobContainerCreates> for JobContainerRemoval {
    fn from(created: shoal_protocol::containers::JobContainerCreates) -> Self {
        Self {
            containers: created.containers,
            volumes: created.volumes,
            networks: created.networks,
        }
    }
}

#[cfg(test)]
mod tests;
