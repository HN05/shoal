//! Which CI jobs run under a jobserver the daemon grants.
use shoal_core::config::repo::CONTAINER_LABEL;
use shoal_protocol::model::in_workspace_containers;

/// Whether a job of `labels` runs under a jobserver. Its steps must reach
/// Shoal, on the host or in a workspace's containers, memory protection
/// must read memory to size its jobs, and its estimate must say what a job
/// costs.
pub(super) fn runs_under_jobserver(
    labels: &[String],
    memory_read: bool,
    estimate_known: bool,
) -> bool {
    let reaches_shoal =
        !labels.iter().any(|label| label == CONTAINER_LABEL) || in_workspace_containers(labels);
    reaches_shoal && memory_read && estimate_known
}

#[cfg(test)]
mod tests;
