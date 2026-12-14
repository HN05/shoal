//! Which CI jobs run under a jobserver the daemon grants, and how their
//! steps reach it. `docs/design/runner.md` says why only `CARGO_MAKEFLAGS`
//! names it.
use std::path::{Path, PathBuf};

use shoal_core::{config::repo::CONTAINER_LABEL, jobserver::fifo_flags};
use shoal_protocol::model::in_workspace_containers;

const VARIABLE: &str = "CARGO_MAKEFLAGS";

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

/// The fifo of a job whose `TMPDIR` is `tmp_dir`, which a workspace's
/// containers mount; none where its steps could not read the path.
pub(super) fn fifo(tmp_dir: &Path) -> Option<PathBuf> {
    let path = tmp_dir.join("shoal-jobserver");
    fifo_flags(&path).map(|_| path)
}

/// The variable that names `fifo` to a job's steps.
pub(super) fn variable(fifo: &Path) -> Option<(String, String)> {
    Some((VARIABLE.to_owned(), fifo_flags(fifo)?))
}

#[cfg(test)]
mod tests;
