//! What containers use, as their runtime reports it, and the labels that find
//! a CI job's containers.

/// What a project's running containers use together.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ContainerUsage {
    /// Percent of one core.
    pub cpu_percent: f64,
    pub memory_bytes: u64,
    /// What of `memory_bytes` their removal frees no RAM of: what they
    /// swapped out and their active page cache.
    pub outlasting_bytes: u64,
}

impl ContainerUsage {
    /// What these containers and `other` use together.
    #[must_use]
    pub fn plus(&self, other: &Self) -> Self {
        Self {
            cpu_percent: self.cpu_percent + other.cpu_percent,
            memory_bytes: self.memory_bytes.saturating_add(other.memory_bytes),
            outlasting_bytes: self.outlasting_bytes.saturating_add(other.outlasting_bytes),
        }
    }
}

/// The label that names the space of a CI job's container.
pub const JOB_SPACE_LABEL: &str = "shoal.space";
/// The label that names the daemon that ran a CI job's container.
pub const JOB_DAEMON_LABEL: &str = "shoal.daemon";

/// The daemon a CI job's containers belong to, by its state directory, so
/// that a daemon finds its own jobs' containers among those of other
/// daemons on the same runtime.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ContainerOwner(String);

impl ContainerOwner {
    /// The daemon of the state directory `state`.
    pub fn of_state(state: &std::path::Path) -> Self {
        Self(state.display().to_string())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// The labels of the containers of the CI job in `space`.
    pub fn job_labels(&self, space: &shoal_ids::space_ids::SpaceId) -> Vec<(String, String)> {
        vec![
            (JOB_SPACE_LABEL.to_owned(), space.to_string()),
            (JOB_DAEMON_LABEL.to_owned(), self.0.clone()),
        ]
    }
}

/// The container runtime that runs CI jobs' containers on this machine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRuntime {
    /// Which runtime it is, whose CLI talks to it.
    pub runtime: shoal_protocol::containers::ContainerRuntime,
    /// Its API, as `DOCKER_HOST` names it.
    pub docker_host: String,
    pub mode: RuntimeMode,
}

impl JobRuntime {
    /// The runtime's CLI, as it talks to this runtime's API.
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

/// What looking for the runtime that runs CI jobs' containers found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeAnswer {
    Serves(JobRuntime),
    /// No runtime's socket exists here.
    Absent,
    /// A runtime's socket exists, but its API did not answer in time, as
    /// while Podman's socket-activated service starts.
    Unanswered,
}

/// Whether this machine runs a repository's jobs in a workspace's
/// containers, as far as its runner and runtime answer.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WorkspaceContainerJobs {
    Runs,
    RunsNone,
    /// A lookup the answer needs failed or did not answer in time.
    Unanswered,
}

/// Why this machine runs no work in containers that reach a workspace, such
/// as a `[shoal, docker]` job or a seed build in an image.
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
    /// What the machine's owner can do about it.
    pub fn owner_step(self) -> Option<&'static str> {
        match self {
            Self::Rootful => Some("Run Docker or Podman rootless"),
            Self::NoRuntime | Self::NotLinux => None,
        }
    }
}

impl std::error::Error for NoWorkspaceContainers {}

/// Whether a machine of `os` whose container runtime is `runtime` runs work
/// in containers that reach a workspace. Only a rootless runtime makes the
/// files a container's root writes the user's, and Docker Desktop's bind
/// mounts through its VM make a large build tree slow.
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

/// Whether a machine of `os` may run work in containers that reach a
/// workspace, whatever its runtime.
pub fn workspace_containers_on(os: &str) -> Result<(), NoWorkspaceContainers> {
    match os {
        "linux" => Ok(()),
        _ => Err(NoWorkspaceContainers::NotLinux),
    }
}

/// Whom a runtime's containers run as on the host.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RuntimeMode {
    /// As root, whatever user an image names.
    Rootful,
    /// In the user's own namespace, whose root is the user: a file a
    /// container's root writes in a bind mount is the user's.
    Rootless,
}

/// The APIs that CI jobs' containers run on, by each API's `DOCKER_HOST`,
/// as the usage sample reads them.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JobContainerHosts {
    /// Those of running jobs, which a sample must read to be complete.
    pub running: std::collections::BTreeSet<String>,
    /// Those that only ended jobs name, whose containers a failed removal
    /// left: read where they answer, since containers there may still run.
    pub ended: std::collections::BTreeSet<String>,
}

/// What removing a CI job's containers deletes: the containers, then the
/// named volumes they mount and the networks they joined, which a container
/// in use keeps.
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

    /// What this removal and `other` delete, each once.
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
