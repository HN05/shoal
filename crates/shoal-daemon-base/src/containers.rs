//! What containers use, as their runtime reports it, and the labels that find
//! a CI job's containers.

/// What a project's running containers use together.
#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct ContainerUsage {
    /// Percent of one core.
    pub cpu_percent: f64,
    pub memory_bytes: u64,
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
